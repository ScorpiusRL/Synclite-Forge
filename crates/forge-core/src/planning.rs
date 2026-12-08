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
            return Err(ApplicationError::Domain(forge_domain::DomainError::InvalidValue {
                kind: "selected profile",
                reason: "the same profile was selected more than once".into(),
            }));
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
            visit_component(root, registry, &mut states, &mut traversal, &mut ordered_components)?;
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
        append_component_operations(
            registry,
            &ordered_components,
            &package_owners,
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

    let component =
        registry.component(id).ok_or_else(|| ApplicationError::UnknownComponent(id.to_string()))?;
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

/// Emit package and service operations in deterministic component order.
///
/// Operations are grouped by component, and components are visited in the
/// already computed topological order, so every operation of a prerequisite
/// component precedes every operation of a dependent component. Each operation
/// declares the operations of its transitive prerequisites in `depends_on`,
/// which keeps the dependency edge visible even when an intermediate component
/// contributes no operation of its own.
fn append_component_operations(
    registry: &DefinitionRegistry,
    component_order: &[ComponentId],
    package_owners: &PackageOwners,
    service_owners: &ServiceOwners,
    snapshot: &SystemSnapshot,
    operations: &mut Vec<Operation>,
    warnings: &mut Vec<PlanWarning>,
) -> Result<(), ApplicationError> {
    let observed_packages: BTreeMap<&PackageName, bool> =
        snapshot.packages.iter().map(|item| (&item.name, item.installed)).collect();
    let observed_services: BTreeMap<&ServiceName, Option<bool>> =
        snapshot.services.iter().map(|item| (&item.name, item.enabled)).collect();

    let mut packages_by_component: BTreeMap<&ComponentId, Vec<&PackageName>> = BTreeMap::new();
    for (package, component) in package_owners {
        match observed_packages.get(package) {
            Some(true) => {}
            Some(false) => packages_by_component.entry(component).or_default().push(package),
            None => warnings.push(PlanWarning {
                code: "package-state-unknown".into(),
                message: format!(
                    "The installed state of package {package} could not be determined; it was not added to the plan."
                ),
            }),
        }
    }

    let mut services_by_component: BTreeMap<&ComponentId, Vec<(&ServiceName, bool)>> =
        BTreeMap::new();
    for (service, (enabled, component)) in service_owners {
        services_by_component.entry(component).or_default().push((service, *enabled));
    }

    let mut own_operations: BTreeMap<ComponentId, Vec<OperationId>> = BTreeMap::new();
    let mut prerequisite_operations: BTreeMap<ComponentId, BTreeSet<OperationId>> = BTreeMap::new();

    for (component_index, component) in component_order.iter().enumerate() {
        let definition = registry
            .component(component)
            .ok_or_else(|| ApplicationError::UnknownComponent(component.to_string()))?;

        let mut prerequisites = BTreeSet::new();
        for dependency in &definition.dependencies {
            if let Some(operations) = prerequisite_operations.get(dependency) {
                prerequisites.extend(operations.iter().cloned());
            }
            if let Some(operations) = own_operations.get(dependency) {
                prerequisites.extend(operations.iter().cloned());
            }
        }

        let mut emitted = Vec::new();

        if let Some(packages) = packages_by_component.get(component) {
            let packages = packages.iter().map(|package| (*package).clone()).collect::<Vec<_>>();
            // IDs are based on deterministic topological position, not the
            // component identifier length (which may already be 128 bytes).
            let id = OperationId::new(format!("install-{component_index}"))?;
            operations.push(Operation {
                id: id.clone(),
                component: Some(component.clone()),
                summary: format!(
                    "Install {}",
                    packages.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
                ),
                kind: OperationKind::InstallPackages { packages },
                target: OperationTarget::TargetSystem,
                risk: OperationRisk::Moderate,
                privilege: PrivilegeRequirement::Elevated,
                depends_on: prerequisites.iter().cloned().collect(),
            });
            emitted.push(id);
        }

        if let Some(services) = services_by_component.get(component) {
            for (service_index, &(service, desired)) in services.iter().enumerate() {
                match observed_services.get(service) {
                    Some(Some(current)) if *current == desired => {}
                    Some(Some(_)) => {
                        // A service is enabled only after the packages of this
                        // component are installed.
                        let mut depends_on = prerequisites.clone();
                        depends_on.extend(emitted.iter().cloned());
                        let id = OperationId::new(format!(
                            "service-{component_index}-{service_index}"
                        ))?;
                        operations.push(Operation {
                            id: id.clone(),
                            component: Some(component.clone()),
                            summary: format!(
                                "{} service {service}",
                                if desired { "Enable" } else { "Disable" }
                            ),
                            kind: OperationKind::SetServiceEnabled {
                                service: service.clone(),
                                enabled: desired,
                            },
                            target: OperationTarget::TargetSystem,
                            risk: OperationRisk::Moderate,
                            privilege: PrivilegeRequirement::Elevated,
                            depends_on: depends_on.into_iter().collect(),
                        });
                        emitted.push(id);
                    }
                    Some(None) | None => warnings.push(PlanWarning {
                        code: "service-state-unknown".into(),
                        message: format!(
                            "The enabled state of service {service} is unknown; no service operation was generated."
                        ),
                    }),
                }
            }
        }

        prerequisite_operations.insert(component.clone(), prerequisites);
        if !emitted.is_empty() {
            own_operations.insert(component.clone(), emitted);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Mutex,
            atomic::{AtomicU64, Ordering},
        },
    };

    use forge_domain::{OperatingSystemInfo, PackageObservation, ServiceObservation, TargetUser};
    use forge_system::{SystemError, SystemInspector};

    struct FakeInspector {
        snapshot: SystemSnapshot,
        scopes: Mutex<Vec<InspectionScope>>,
    }

    impl FakeInspector {
        fn new(snapshot: SystemSnapshot) -> Self {
            Self { snapshot, scopes: Mutex::new(Vec::new()) }
        }

        #[allow(clippy::expect_used)]
        fn recorded_scopes(&self) -> Vec<InspectionScope> {
            self.scopes.lock().expect("scope mutex").clone()
        }
    }

    impl SystemInspector for FakeInspector {
        #[allow(clippy::expect_used)]
        fn inspect(
            &self,
            _target: &TargetContext,
            scope: &InspectionScope,
        ) -> Result<SystemSnapshot, SystemError> {
            self.scopes.lock().expect("scope mutex").push(scope.clone());
            Ok(self.snapshot.clone())
        }
    }

    struct FailingInspector;

    impl SystemInspector for FailingInspector {
        fn inspect(
            &self,
            _target: &TargetContext,
            _scope: &InspectionScope,
        ) -> Result<SystemSnapshot, SystemError> {
            Err(SystemError::Unavailable("test inspection"))
        }
    }

    #[allow(clippy::expect_used)]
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

    #[allow(clippy::expect_used)]
    fn request() -> SetupPlanRequest {
        request_for(&["workstation"])
    }

    #[allow(clippy::expect_used)]
    fn request_for(profiles: &[&str]) -> SetupPlanRequest {
        SetupPlanRequest {
            plan_id: PlanId::new("setup-test").expect("plan id"),
            target: TargetContext::setup(
                "/",
                Some(TargetUser::new("tester", "/home/tester").expect("target user")),
            )
            .expect("target"),
            profiles: profiles.iter().map(|id| profile_id(id)).collect(),
        }
    }

    #[allow(clippy::expect_used)]
    fn registry() -> DefinitionRegistry {
        DefinitionRegistry::load(&temp_definitions()).expect("registry")
    }

    #[allow(clippy::expect_used)]
    fn profile_id(value: &str) -> ProfileId {
        ProfileId::new(value).expect("profile id")
    }

    #[allow(clippy::expect_used)]
    fn write_component(root: &Path, name: &str, contents: &str) {
        fs::write(root.join("components").join(name), contents).expect("component fixture");
    }

    #[allow(clippy::expect_used)]
    fn write_profile(root: &Path, name: &str, contents: &str) {
        fs::write(root.join("profiles").join(name), contents).expect("profile fixture");
    }

    #[allow(clippy::expect_used)]
    fn package(name: &str, installed: bool) -> PackageObservation {
        PackageObservation {
            name: PackageName::new(name).expect("package"),
            installed,
            version: None,
        }
    }

    #[allow(clippy::expect_used)]
    fn service(name: &str, enabled: Option<bool>) -> ServiceObservation {
        ServiceObservation { name: ServiceName::new(name).expect("service"), enabled, active: None }
    }

    fn snapshot(
        packages: Vec<PackageObservation>,
        services: Vec<ServiceObservation>,
    ) -> SystemSnapshot {
        SystemSnapshot { os: None, packages, services }
    }

    #[allow(clippy::expect_used)]
    fn load(root: &Path) -> DefinitionRegistry {
        DefinitionRegistry::load(root).expect("registry")
    }

    fn component_names(plan: &InstallationPlan) -> Vec<&str> {
        plan.operations
            .iter()
            .filter_map(|operation| operation.component.as_ref().map(ComponentId::as_str))
            .collect()
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn builds_deterministic_plan_for_missing_packages_and_services() {
        let observed = SystemSnapshot {
            os: Some(OperatingSystemInfo {
                id: Some("arch".into()),
                version: Some("rolling".into()),
                architecture: None,
            }),
            packages: vec![package("git", false), package("vim", false)],
            services: vec![service("sshd.service", Some(false))],
        };
        let planner = SetupPlanner::new(FakeInspector::new(observed));
        let registry = registry();
        let first = planner.plan(&registry, request()).expect("plan");
        let second = planner.plan(&registry, request()).expect("same plan");

        assert_eq!(first, second);
        assert_eq!(
            first.selected_components,
            vec![ComponentId::new("base").expect("id"), ComponentId::new("editor").expect("id")]
        );
        assert_eq!(component_names(&first), vec!["base", "editor", "editor"]);
        assert_eq!(first.operations.len(), 3);
        assert_eq!(first.operations[1].depends_on, vec![first.operations[0].id.clone()]);
        assert_eq!(
            first.operations[2].depends_on,
            vec![first.operations[0].id.clone(), first.operations[1].id.clone()]
        );
        assert!(matches!(&first.operations[0].kind, OperationKind::InstallPackages { .. }));
        assert!(matches!(
            &first.operations[2].kind,
            OperationKind::SetServiceEnabled { enabled: true, .. }
        ));
        assert!(
            first
                .operations
                .iter()
                .all(|operation| operation.target == OperationTarget::TargetSystem)
        );
        assert_eq!(first.fingerprint, PlanFingerprint::calculate(&first));
        first.validate().expect("valid plan");

        let scopes = planner.inspector.recorded_scopes();
        assert_eq!(scopes.len(), 2);
        assert!(!scopes[0].operating_system);
        assert_eq!(
            scopes[0].packages,
            Some(vec![
                PackageName::new("git").expect("package"),
                PackageName::new("vim").expect("package"),
            ])
        );
        assert_eq!(scopes[0].services, vec![ServiceName::new("sshd.service").expect("service")]);
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn unknown_observations_are_warnings_not_false_facts() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let plan = planner.plan(&registry(), request()).expect("plan");
        assert!(plan.operations.is_empty());
        assert_eq!(plan.warnings.len(), 3);
        assert_eq!(
            plan.warnings.iter().filter(|warning| warning.code == "package-state-unknown").count(),
            2
        );
        assert_eq!(
            plan.warnings.iter().filter(|warning| warning.code == "service-state-unknown").count(),
            1
        );
        plan.validate().expect("valid empty plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn rejects_full_install_context_for_setup_planning() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let mut request = request();
        request.target = TargetContext::full_install("/mnt/target", "/run/live", None)
            .expect("full install target");
        assert!(matches!(planner.plan(&registry(), request), Err(ApplicationError::NotSetupMode)));
    }

    #[test]
    #[allow(clippy::expect_used)]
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
    #[allow(clippy::expect_used)]
    fn rejects_duplicate_profile_selection() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let mut request = request();
        request.profiles.push(ProfileId::new("workstation").expect("profile id"));
        assert!(matches!(planner.plan(&registry(), request), Err(ApplicationError::Domain(_))));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn target_user_is_not_required_for_system_scope_operations() {
        let observed = snapshot(
            vec![package("git", false), package("vim", false)],
            vec![service("sshd.service", Some(false))],
        );
        let planner = SetupPlanner::new(FakeInspector::new(observed));
        let mut request = request();
        request.target = TargetContext::setup("/", None).expect("target");
        let plan = planner.plan(&registry(), request).expect("plan");
        assert_eq!(plan.operations.len(), 3);
        assert!(
            plan.operations
                .iter()
                .all(|operation| operation.target == OperationTarget::TargetSystem)
        );
        assert!(plan.operations.iter().all(|operation| {
            !matches!(
                operation.target,
                OperationTarget::LiveEnvironment | OperationTarget::BlockDevice(_)
            )
        }));
        plan.validate().expect("valid setup plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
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
        assert!(
            plan.operations
                .iter()
                .all(|operation| !matches!(&operation.kind, OperationKind::DeployFile { .. }))
        );
    }

    #[test]
    #[allow(clippy::expect_used)]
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
    #[allow(clippy::expect_used)]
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
    #[allow(clippy::expect_used)]
    fn detects_dependency_cycles() {
        let root = temp_definitions();
        fs::write(
            root.join("components/base.toml"),
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = [\"editor\"]\nconflicts = []\n",
        )
        .expect("replace base fixture");
        let registry = DefinitionRegistry::load(&root).expect("registry");
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let error = planner.plan(&registry, request()).expect_err("cycle must be rejected");
        let ApplicationError::DependencyCycle(message) = error else {
            panic!("expected a dependency cycle, got {error}");
        };
        assert_eq!(message, "base -> editor -> base");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn empty_profile_produces_an_empty_plan() {
        let root = temp_definitions();
        write_profile(
            &root,
            "empty.toml",
            "schema_version = 1\nid = \"empty\"\nname = \"Empty\"\ncomponents = []\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let plan = planner.plan(&registry, request_for(&["empty"])).expect("plan");

        assert_eq!(plan.selected_profiles, vec![profile_id("empty")]);
        assert!(plan.selected_components.is_empty());
        assert!(plan.operations.is_empty());
        assert!(plan.warnings.is_empty());
        assert_eq!(plan.fingerprint, PlanFingerprint::calculate(&plan));
        plan.validate().expect("valid empty plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn multiple_profiles_share_dependencies_without_duplicates() {
        let root = temp_definitions();
        write_profile(
            &root,
            "base-only.toml",
            "schema_version = 1\nid = \"base-only\"\nname = \"Base only\"\ncomponents = [\"base\"]\n",
        );
        write_profile(
            &root,
            "editor-only.toml",
            "schema_version = 1\nid = \"editor-only\"\nname = \"Editor only\"\ncomponents = [\"editor\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![package("git", false), package("vim", false)],
            vec![service("sshd.service", Some(false))],
        )));
        let plan =
            planner.plan(&registry, request_for(&["editor-only", "base-only"])).expect("plan");

        assert_eq!(
            plan.selected_profiles,
            vec![profile_id("base-only"), profile_id("editor-only")]
        );
        assert_eq!(
            plan.selected_components,
            vec![ComponentId::new("base").expect("id"), ComponentId::new("editor").expect("id")]
        );
        assert_eq!(plan.operations.len(), 3);
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn multiple_components_requesting_the_same_package_generate_one_operation() {
        let root = temp_definitions();
        write_component(
            &root,
            "tools.toml",
            "schema_version = 1\nid = \"tools\"\nname = \"Tools\"\ndependencies = []\nconflicts = []\n[desired_state]\npackages = [\"git\"]\n",
        );
        write_profile(
            &root,
            "shared.toml",
            "schema_version = 1\nid = \"shared\"\nname = \"Shared\"\ncomponents = [\"base\", \"tools\"]\n",
        );
        let registry = load(&root);
        let planner =
            SetupPlanner::new(FakeInspector::new(snapshot(vec![package("git", false)], vec![])));
        let plan = planner.plan(&registry, request_for(&["shared"])).expect("plan");

        assert_eq!(plan.operations.len(), 1);
        let OperationKind::InstallPackages { packages } = &plan.operations[0].kind else {
            panic!("expected a package operation");
        };
        assert_eq!(packages, &vec![PackageName::new("git").expect("package")]);
        assert_eq!(plan.operations[0].component.as_ref().map(ComponentId::as_str), Some("base"));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn same_service_desired_by_two_components_is_merged() {
        let root = temp_definitions();
        write_component(
            &root,
            "base.toml",
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = true\n",
        );
        write_component(
            &root,
            "tools.toml",
            "schema_version = 1\nid = \"tools\"\nname = \"Tools\"\ndependencies = []\nconflicts = []\n[desired_state]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = true\n",
        );
        write_profile(
            &root,
            "shared.toml",
            "schema_version = 1\nid = \"shared\"\nname = \"Shared\"\ncomponents = [\"base\", \"tools\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![],
            vec![service("sshd.service", Some(false))],
        )));
        let plan = planner.plan(&registry, request_for(&["shared"])).expect("plan");

        assert_eq!(plan.operations.len(), 1);
        assert!(matches!(
            plan.operations[0].kind,
            OperationKind::SetServiceEnabled { enabled: true, .. }
        ));
        assert_eq!(plan.operations[0].component.as_ref().map(ComponentId::as_str), Some("base"));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn unknown_service_state_is_not_treated_as_disabled() {
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![package("git", true), package("vim", true)],
            vec![service("sshd.service", None)],
        )));
        let plan = planner.plan(&registry(), request()).expect("plan");

        assert!(plan.operations.is_empty());
        assert_eq!(plan.warnings.len(), 1);
        assert_eq!(plan.warnings[0].code, "service-state-unknown");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn disables_service_when_observed_enabled() {
        let root = temp_definitions();
        write_component(
            &root,
            "stop.toml",
            "schema_version = 1\nid = \"stop\"\nname = \"Stop\"\ndependencies = []\nconflicts = []\n[desired_state]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = false\n",
        );
        write_profile(
            &root,
            "stop.toml",
            "schema_version = 1\nid = \"stop\"\nname = \"Stop\"\ncomponents = [\"stop\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![],
            vec![service("sshd.service", Some(true))],
        )));
        let plan = planner.plan(&registry, request_for(&["stop"])).expect("plan");

        assert_eq!(plan.operations.len(), 1);
        assert!(matches!(
            plan.operations[0].kind,
            OperationKind::SetServiceEnabled { enabled: false, .. }
        ));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn service_already_in_desired_state_generates_no_operation() {
        let root = temp_definitions();
        write_component(
            &root,
            "on.toml",
            "schema_version = 1\nid = \"on\"\nname = \"On\"\ndependencies = []\nconflicts = []\n[desired_state]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = true\n",
        );
        write_profile(
            &root,
            "on.toml",
            "schema_version = 1\nid = \"on\"\nname = \"On\"\ncomponents = [\"on\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![],
            vec![service("sshd.service", Some(true))],
        )));
        let plan = planner.plan(&registry, request_for(&["on"])).expect("plan");

        assert!(plan.operations.is_empty());
        assert!(plan.warnings.is_empty());
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn long_component_identifier_produces_bounded_operation_ids() {
        let root = temp_definitions();
        let long_id = "a".repeat(128);
        write_component(
            &root,
            "long.toml",
            &format!(
                "schema_version = 1\nid = \"{long_id}\"\nname = \"Long\"\ndependencies = []\nconflicts = []\n[desired_state]\npackages = [\"git\"]\n"
            ),
        );
        write_profile(
            &root,
            "long.toml",
            &format!(
                "schema_version = 1\nid = \"long\"\nname = \"Long\"\ncomponents = [\"{long_id}\"]\n"
            ),
        );
        let registry = load(&root);
        let planner =
            SetupPlanner::new(FakeInspector::new(snapshot(vec![package("git", false)], vec![])));
        let plan = planner.plan(&registry, request_for(&["long"])).expect("plan");

        assert_eq!(plan.operations.len(), 1);
        assert_eq!(
            plan.operations[0].component.as_ref().map(ComponentId::as_str),
            Some(long_id.as_str())
        );
        assert!(plan.operations[0].id.as_str().len() <= 128);
        plan.validate().expect("valid plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn dependency_service_operations_precede_dependent_package_operations() {
        let root = temp_definitions();
        write_component(
            &root,
            "base.toml",
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = true\n",
        );
        write_component(
            &root,
            "editor.toml",
            "schema_version = 1\nid = \"editor\"\nname = \"Editor\"\ndependencies = [\"base\"]\nconflicts = []\n[desired_state]\npackages = [\"vim\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![package("vim", false)],
            vec![service("sshd.service", Some(false))],
        )));
        let plan = planner.plan(&registry, request()).expect("plan");

        assert_eq!(component_names(&plan), vec!["base", "editor"]);
        assert_eq!(plan.operations.len(), 2);
        assert!(matches!(
            plan.operations[0].kind,
            OperationKind::SetServiceEnabled { enabled: true, .. }
        ));
        assert!(matches!(plan.operations[1].kind, OperationKind::InstallPackages { .. }));
        assert_eq!(plan.operations[1].depends_on, vec![plan.operations[0].id.clone()]);
        plan.validate().expect("valid plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn transitive_dependency_operations_reach_dependent_component() {
        let root = temp_definitions();
        write_component(
            &root,
            "base.toml",
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\npackages = [\"git\"]\n",
        );
        write_component(
            &root,
            "middle.toml",
            "schema_version = 1\nid = \"middle\"\nname = \"Middle\"\ndependencies = [\"base\"]\nconflicts = []\n",
        );
        write_component(
            &root,
            "top.toml",
            "schema_version = 1\nid = \"top\"\nname = \"Top\"\ndependencies = [\"middle\"]\nconflicts = []\n[desired_state]\npackages = [\"vim\"]\n",
        );
        write_profile(
            &root,
            "top.toml",
            "schema_version = 1\nid = \"top\"\nname = \"Top\"\ncomponents = [\"top\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![package("git", false), package("vim", false)],
            vec![],
        )));
        let plan = planner.plan(&registry, request_for(&["top"])).expect("plan");

        assert_eq!(
            plan.selected_components,
            vec![
                ComponentId::new("base").expect("id"),
                ComponentId::new("middle").expect("id"),
                ComponentId::new("top").expect("id"),
            ]
        );
        assert_eq!(component_names(&plan), vec!["base", "top"]);
        assert_eq!(plan.operations[1].depends_on, vec![plan.operations[0].id.clone()]);
        plan.validate().expect("valid plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn independent_dependency_branches_are_deterministic() {
        let root = temp_definitions();
        for (id, dependencies, package) in [
            ("alpha", "", "alpha-pkg"),
            ("beta", "", "beta-pkg"),
            ("gamma", "dependencies = [\"alpha\"]\n", "gamma-pkg"),
            ("delta", "dependencies = [\"beta\"]\n", "delta-pkg"),
        ] {
            write_component(
                &root,
                &format!("{id}.toml"),
                &format!(
                    "schema_version = 1\nid = \"{id}\"\nname = \"{id}\"\n{dependencies}conflicts = []\n[desired_state]\npackages = [\"{package}\"]\n"
                ),
            );
        }
        write_profile(
            &root,
            "branches.toml",
            "schema_version = 1\nid = \"branches\"\nname = \"Branches\"\ncomponents = [\"gamma\", \"delta\"]\n",
        );
        let registry = load(&root);
        let planner = SetupPlanner::new(FakeInspector::new(snapshot(
            vec![
                package("alpha-pkg", false),
                package("beta-pkg", false),
                package("gamma-pkg", false),
                package("delta-pkg", false),
            ],
            vec![],
        )));
        let first = planner.plan(&registry, request_for(&["branches"])).expect("plan");
        let second = planner.plan(&registry, request_for(&["branches"])).expect("plan");

        assert_eq!(first, second);
        assert_eq!(component_names(&first), vec!["beta", "delta", "alpha", "gamma"]);
        first.validate().expect("valid plan");
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn inspector_failure_is_propagated_as_an_application_error() {
        let planner = SetupPlanner::new(FailingInspector);
        let error = planner.plan(&registry(), request()).expect_err("inspection must fail");
        assert!(matches!(
            error,
            ApplicationError::System(SystemError::Unavailable("test inspection"))
        ));
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn unknown_profile_is_rejected_before_inspection() {
        let planner = SetupPlanner::new(FakeInspector::new(SystemSnapshot::default()));
        let error =
            planner.plan(&registry(), request_for(&["missing"])).expect_err("unknown profile");
        assert!(matches!(error, ApplicationError::UnknownProfile(profile) if profile == "missing"));
        assert!(planner.inspector.recorded_scopes().is_empty());
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn facade_exposes_setup_planning() {
        let observed = snapshot(
            vec![package("git", false), package("vim", false)],
            vec![service("sshd.service", Some(false))],
        );
        let application = crate::ForgeApplication::new(registry(), FakeInspector::new(observed));
        let plan = application.create_setup_plan(request()).expect("plan");

        assert_eq!(plan.selected_components.len(), 2);
        assert_eq!(plan.operations.len(), 3);
    }
}
