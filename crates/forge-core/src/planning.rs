//! Deterministic, read-only desired-state planning.

use std::collections::{BTreeMap, BTreeSet};

use forge_components::DefinitionRegistry;
use forge_domain::{
    ComponentDefinition, ComponentId, ExecutionMode, InstallationPlan, Operation, OperationId,
    OperationKind, OperationRisk, OperationTarget, PackageName, PlanAssumption, PlanFingerprint,
    PlanId, PlanWarning, PrivilegeRequirement, ProfileId, ServiceName, SystemSnapshot,
    TargetContext,
};
use forge_system::{InspectionScope, SystemInspector};

use crate::ApplicationError;

/// Inputs that must be selected explicitly before a Setup plan can be built.
#[derive(Debug, Clone)]
pub struct SetupPlanRequest {
    pub plan_id: PlanId,
    pub target: TargetContext,
    pub profiles: Vec<ProfileId>,
}

/// Builds plans from validated definitions and read-only system observations.
pub struct SetupPlanner<I> {
    inspector: I,
}

impl<I> SetupPlanner<I>
where
    I: SystemInspector,
{
    pub fn new(inspector: I) -> Self {
        Self { inspector }
    }

    /// Resolve selected profiles and produce a deterministic Setup plan.
    ///
    /// Planning performs inspection only. It does not execute operations,
    /// mutate files/packages/services, or create a user approval.
    pub fn plan(
        &self,
        registry: &DefinitionRegistry,
        request: SetupPlanRequest,
    ) -> Result<InstallationPlan, ApplicationError> {
        if request.target.mode() != ExecutionMode::Setup {
            return Err(ApplicationError::NotSetupMode);
        }
        if request.profiles.is_empty() {
            return Err(ApplicationError::NoProfilesSelected);
        }

        let mut selected_profiles = request.profiles;
        selected_profiles.sort();
        if selected_profiles.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(ApplicationError::Domain(
                forge_domain::DomainError::InvalidValue {
                    kind: "selected profile",
                    reason: "the same profile was selected more than once".into(),
                },
            ));
        }

        let mut roots = Vec::new();
        for profile_id in &selected_profiles {
            let profile = registry
                .profile(profile_id)
                .ok_or_else(|| ApplicationError::UnknownProfile(profile_id.to_string()))?;
            roots.extend(profile.components.iter().cloned());
        }
        roots.sort();
        roots.dedup();

        let mut states = BTreeMap::new();
        let mut traversal = Vec::new();
        let mut ordered_components = Vec::new();
        for root in &roots {
            visit_component(
                root,
                registry,
                &mut states,
                &mut traversal,
                &mut ordered_components,
            )?;
        }

        let selected: BTreeSet<ComponentId> = ordered_components.iter().cloned().collect();
        validate_conflicts(registry, &ordered_components, &selected)?;

        let (package_owners, service_owners, file_count) =
            collect_desired_state(registry, &ordered_components)?;

        let package_names: Vec<PackageName> = package_owners.keys().cloned().collect();
        let service_names: Vec<ServiceName> = service_owners.keys().cloned().collect();
        let scope = InspectionScope {
            operating_system: false,
            packages: Some(package_names),
            services: service_names,
        };
        let snapshot = self.inspector.inspect(&request.target, &scope)?;

        let mut warnings = Vec::new();
        let mut operations = Vec::new();
        append_package_operations(
            &package_owners,
            &ordered_components,
            registry,
            &snapshot,
            &mut operations,
            &mut warnings,
        )?;
        append_service_operations(
            &service_owners,
            &snapshot,
            &mut operations,
            &mut warnings,
        )?;

        if file_count > 0 {
            warnings.push(PlanWarning {
                code: "file-planning-deferred".into(),
                message: format!(
                    "{file_count} desired file entry/entries were found, but explicit file target scope and content inspection are not yet part of the Setup planner; no file operation was generated."
                ),
            });
        }

        let assumptions = vec![PlanAssumption {
            description: "Only package installation and service enablement are planned. No operation is executed by this workflow.".into(),
        }];

        let mut plan = InstallationPlan {
            id: request.plan_id,
            mode: ExecutionMode::Setup,
            target: request.target,
            selected_profiles,
            selected_components: ordered_components,
            operations,
            warnings,
            assumptions,
            requires_reboot: false,
            fingerprint: PlanFingerprint::from_sha256_hex("0".repeat(64))?,
        };
        plan.validate()?;
        plan.recompute_fingerprint();
        Ok(plan)
    }
}

/// Depth-first dependency traversal. Dependencies are visited in identifier
/// order, so equivalent registries always produce the same component order.
fn visit_component(
    id: &ComponentId,
    registry: &DefinitionRegistry,
    states: &mut BTreeMap<ComponentId, u8>,
    traversal: &mut Vec<ComponentId>,
    ordered: &mut Vec<ComponentId>,
) -> Result<(), ApplicationError> {
    match states.get(id).copied() {
        Some(2) => return Ok(()),
        Some(1) => {
            let start = traversal.iter().position(|item| item == id).unwrap_or(0);
            let mut cycle: Vec<String> =
                traversal[start..].iter().map(ToString::to_string).collect();
            cycle.push(id.to_string());
            return Err(ApplicationError::DependencyCycle(cycle.join(" -> ")));
        }
        _ => {}
    }

    let component = registry
        .component(id)
        .ok_or_else(|| ApplicationError::UnknownComponent(id.to_string()))?;
    states.insert(id.clone(), 1);
    traversal.push(id.clone());

    let mut dependencies = component.dependencies.clone();
    dependencies.sort();
    for dependency in &dependencies {
        visit_component(dependency, registry, states, traversal, ordered)?;
    }

    traversal.pop();
    states.insert(id.clone(), 2);
    ordered.push(id.clone());
    Ok(())
}

fn validate_conflicts(
    registry: &DefinitionRegistry,
    ordered: &[ComponentId],
    selected: &BTreeSet<ComponentId>,
) -> Result<(), ApplicationError> {
    for id in ordered {
        let component = registry
            .component(id)
            .ok_or_else(|| ApplicationError::UnknownComponent(id.to_string()))?;
        for conflict in &component.conflicts {
            if selected.contains(conflict) {
                let (first, second) = if id <= conflict {
                    (id.to_string(), conflict.to_string())
                } else {
                    (conflict.to_string(), id.to_string())
                };
                return Err(ApplicationError::ComponentConflict { first, second });
            }
        }
    }
    Ok(())
}

type PackageOwners = BTreeMap<PackageName, ComponentId>;
type ServiceOwners = BTreeMap<ServiceName, (bool, ComponentId)>;

fn collect_desired_state(
    registry: &DefinitionRegistry,
    ordered: &[ComponentId],
) -> Result<(PackageOwners, ServiceOwners, usize), ApplicationError> {
    let mut packages = BTreeMap::new();
    let mut services: ServiceOwners = BTreeMap::new();
    let mut files = 0;

    for id in ordered {
        let component: &ComponentDefinition = registry
            .component(id)
            .ok_or_else(|| ApplicationError::UnknownComponent(id.to_string()))?;
        for package in &component.desired_state.packages {
            packages.entry(package.clone()).or_insert_with(|| id.clone());
        }
        for service in &component.desired_state.services {
            match services.get(&service.name) {
                Some((enabled, _)) if *enabled != service.enabled => {
                    return Err(ApplicationError::DesiredStateConflict {
                        component: id.to_string(),
                        kind: "service",
                        name: service.name.to_string(),
                    });
                }
                Some(_) => {}
                None => {
                    services.insert(service.name.clone(), (service.enabled, id.clone()));
                }
            }
        }
        files += component.desired_state.files.len();
    }

    Ok((packages, services, files))
}

fn append_package_operations(
    owners: &PackageOwners,
    component_order: &[ComponentId],
    registry: &DefinitionRegistry,
    snapshot: &SystemSnapshot,
    operations: &mut Vec<Operation>,
    warnings: &mut Vec<PlanWarning>,
) -> Result<(), ApplicationError> {
    let observed: BTreeMap<PackageName, bool> = snapshot
        .packages
        .iter()
        .map(|item| (item.name.clone(), item.installed))
        .collect();
    let mut by_component: BTreeMap<ComponentId, Vec<PackageName>> = BTreeMap::new();

    for (package, component) in owners {
        match observed.get(package) {
            Some(true) => {}
            Some(false) => by_component
                .entry(component.clone())
                .or_default()
                .push(package.clone()),
            None => warnings.push(PlanWarning {
                code: "package-state-unknown".into(),
                message: format!(
                    "The installed state of package {package} could not be determined; it was not added to the plan."
                ),
            }),
        }
    }

    let mut operation_ids = BTreeMap::new();
    for (index, component) in component_order.iter().enumerate() {
        let Some(packages) = by_component.remove(component) else {
            continue;
        };
        // IDs are based on deterministic topological position, not the
        // component identifier length (which may already be 128 bytes).
        let id = OperationId::new(format!("install-{index}"))?;
        let definition = registry
            .component(component)
            .ok_or_else(|| ApplicationError::UnknownComponent(component.to_string()))?;
        let mut depends_on = definition
            .dependencies
            .iter()
            .filter_map(|dependency| operation_ids.get(dependency).cloned())
            .collect::<Vec<_>>();
        depends_on.sort();
        let summary = format!(
            "Install {}",
            packages.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
        );
        operations.push(Operation {
            id,
            component: Some(component),
            summary,
            kind: OperationKind::InstallPackages { packages },
            target: OperationTarget::TargetSystem,
            risk: OperationRisk::Moderate,
            privilege: PrivilegeRequirement::Elevated,
            depends_on,
        });
        operation_ids.insert(component.clone(), id);
    }
    Ok(())
}

fn append_service_operations(
    owners: &ServiceOwners,
    snapshot: &SystemSnapshot,
    operations: &mut Vec<Operation>,
    warnings: &mut Vec<PlanWarning>,
) -> Result<(), ApplicationError> {
    let observed: BTreeMap<ServiceName, Option<bool>> = snapshot
        .services
        .iter()
        .map(|item| (item.name.clone(), item.enabled))
        .collect();

    for (index, (service, (desired, component))) in owners.iter().enumerate() {
        match observed.get(service) {
            Some(Some(current)) if current == desired => {}
            Some(Some(_)) => operations.push(Operation {
                id: OperationId::new(format!("service-{index}"))?,
                component: Some(component.clone()),
                summary: format!(
                    "{} service {service}",
                    if *desired { "Enable" } else { "Disable" }
                ),
                kind: OperationKind::SetServiceEnabled {
                    service: service.clone(),
                    enabled: *desired,
                },
                target: OperationTarget::TargetSystem,
                risk: OperationRisk::Moderate,
                privilege: PrivilegeRequirement::Elevated,
                depends_on: Vec::new(),
            }),
            Some(None) | None => warnings.push(PlanWarning {
                code: "service-state-unknown".into(),
                message: format!(
                    "The enabled state of service {service} is unknown; no service operation was generated."
                ),
            }),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;
    use std::{fs, path::PathBuf, sync::{Mutex, atomic::{AtomicU64, Ordering}}};

    use forge_domain::{
        OperatingSystemInfo, PackageObservation, ServiceObservation, TargetUser,
    };
    use forge_system::{SystemError, SystemInspector};

    struct FakeInspector {
        snapshot: SystemSnapshot,
        scopes: Mutex<Vec<InspectionScope>>,
    }

    impl FakeInspector {
        fn new(snapshot: SystemSnapshot) -> Self {
            Self { snapshot, scopes: Mutex::new(Vec::new()) }
        }
    }

    impl SystemInspector for FakeInspector {
        fn inspect(
            &self,
            _target: &TargetContext,
            scope: &InspectionScope,
        ) -> Result<SystemSnapshot, SystemError> {
            self.scopes.lock().expect("scope mutex").push(scope.clone());
            Ok(self.snapshot.clone())
        }
    }

    fn temp_definitions() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir()
            .join(format!("forge-core-planner-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("profiles")).expect("profiles");
        fs::create_dir_all(root.join("components")).expect("components");
        fs::create_dir_all(root.join("presets")).expect("presets");
        fs::write(
            root.join("profiles/workstation.toml"),
            "schema_version = 1\nid = \"workstation\"\nname = \"Workstation\"\ncomponents = [\"base\", \"editor\"]\n",
        )
        .expect("profile fixture");
        fs::write(
            root.join("components/base.toml"),
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\npackages = [\"git\"]\n",
        )
        .expect("base fixture");
        fs::write(
            root.join("components/editor.toml"),
            "schema_version = 1\nid = \"editor\"\nname = \"Editor\"\ndependencies = [\"base\"]\nconflicts = []\n[desired_state]\npackages = [\"vim\"]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = true\n",
        )
        .expect("editor fixture");
        root
    }

    fn request() -> SetupPlanRequest {
        SetupPlanRequest {
            plan_id: PlanId::new("setup-test").expect("plan id"),
            target: TargetContext::setup(
                "/",
                Some(TargetUser::new("tester", "/home/tester").expect("target user")),
            )
            .expect("target"),
            profiles: vec![ProfileId::new("workstation").expect("profile id")],
        }
    }

    fn registry() -> DefinitionRegistry {
        DefinitionRegistry::load(&temp_definitions()).expect("registry")
    }

    #[test]
    fn builds_deterministic_plan_for_missing_packages_and_services() {
        let snapshot = SystemSnapshot {
            os: Some(OperatingSystemInfo {
                id: Some("arch".into()),
                version: Some("rolling".into()),
                architecture: None,
            }),
            packages: vec![
                PackageObservation {
                    name: PackageName::new("git").expect("package"),
                    installed: false,
                    version: None,
                },
                PackageObservation {
                    name: PackageName::new("vim").expect("package"),
                    installed: false,
                    version: None,
                },
            ],
            services: vec![ServiceObservation {
                name: ServiceName::new("sshd.service").expect("service"),
                enabled: Some(false),
                active: None,
            }],
        };
        let planner = SetupPlanner::new(FakeInspector::new(snapshot));
        let registry = registry();
        let first = planner.plan(&registry, request()).expect("plan");
        let second = planner.plan(&registry, request()).expect("same plan");
        assert_eq!(first, second);
        assert_eq!(first.selected_components.len(), 2);
        assert_eq!(first.operations.len(), 3);
        assert_eq!(first.operations[0].component.as_ref().map(ComponentId::as_str), Some("base"));
        assert_eq!(first.operations[1].component.as_ref().map(ComponentId::as_str), Some("editor"));
        assert_eq!(first.operations[1].depends_on, vec![first.operations[0].id.clone()]);
        assert!(matches!(
            &first.operations[0].kind,
            OperationKind::InstallPackages { .. }
        ));
        assert!(matches!(
            &first.operations[2].kind,
            OperationKind::SetServiceEnabled { enabled: true, .. }
        ));
        assert_eq!(first.fingerprint, PlanFingerprint::calculate(&first));
    }

    #[test]
    fn unknown_observations_are_warnings_not_false_facts() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let plan = planner.plan(&registry(), request()).expect("plan");
        assert!(plan.operations.is_empty());
        assert_eq!(plan.warnings.len(), 3);
    }

    #[test]
    fn rejects_full_install_context_for_setup_planning() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let mut request = request();
        request.target = TargetContext::full_install("/mnt/target", "/run/live", None)
            .expect("full install target");
        assert!(matches!(planner.plan(&registry(), request), Err(ApplicationError::NotSetupMode)));
    }

    #[test]
    fn rejects_empty_profile_selection() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let mut request = request();
        request.profiles.clear();
        assert!(matches!(
            planner.plan(&registry(), request),
            Err(ApplicationError::NoProfilesSelected)
        ));
    }

    #[test]
    fn rejects_duplicate_profile_selection() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let mut request = request();
        request.profiles.push(ProfileId::new("workstation").expect("profile id"));
        assert!(matches!(planner.plan(&registry(), request), Err(ApplicationError::Domain(_))));
    }

    #[test]
    fn target_user_is_not_required_for_system_scope_operations() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let mut request = request();
        request.target = TargetContext::setup("/", None).expect("target");
        let plan = planner.plan(&registry(), request).expect("plan");
        assert!(plan.operations.iter().all(|op| op.target == OperationTarget::TargetSystem));
    }

    #[test]
    fn defers_file_entries_without_generating_unsafe_operations() {
        let root = temp_definitions();
        fs::write(
            root.join("components/editor.toml"),
            "schema_version = 1\nid = \"editor\"\nname = \"Editor\"\ndependencies = [\"base\"]\nconflicts = []\n[desired_state]\npackages = [\"vim\"]\n[[desired_state.files]]\nsource = \"files/editor.conf\"\ndestination = \".config/editor.conf\"\n",
        )
        .expect("replace component fixture");
        let registry = DefinitionRegistry::load(&root).expect("registry");
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let plan = planner.plan(&registry, request()).expect("plan");
        assert!(plan.warnings.iter().any(|warning| warning.code == "file-planning-deferred"));
        assert!(plan.operations.iter().all(|operation| !matches!(
            &operation.kind,
            OperationKind::DeployFile { .. }
        )));
    }

    #[test]
    fn rejects_conflicting_service_desired_states() {
        let root = temp_definitions();
        fs::write(
            root.join("components/base.toml"),
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = false\n",
        )
        .expect("replace base fixture");
        let registry = DefinitionRegistry::load(&root).expect("registry");
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        assert!(matches!(
            planner.plan(&registry, request()),
            Err(ApplicationError::DesiredStateConflict { .. })
        ));
    }

    #[test]
    fn rejects_selected_component_conflicts() {
        let root = temp_definitions();
        fs::write(
            root.join("components/editor.toml"),
            "schema_version = 1\nid = \"editor\"\nname = \"Editor\"\ndependencies = [\"base\"]\nconflicts = [\"base\"]\n",
        )
        .expect("replace component fixture");
        let registry = DefinitionRegistry::load(&root).expect("registry");
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        assert!(matches!(
            planner.plan(&registry, request()),
            Err(ApplicationError::ComponentConflict { .. })
        ));
    }

    #[test]
    fn detects_dependency_cycles() {
        let root = temp_definitions();
        fs::write(
            root.join("components/base.toml"),
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = [\"editor\"]\nconflicts = []\n",
        )
        .expect("replace base fixture");
        let registry = DefinitionRegistry::load(&root).expect("registry");
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        assert!(matches!(
            planner.plan(&registry, request()),
            Err(ApplicationError::DependencyCycle(_))
        ));
    }
}
