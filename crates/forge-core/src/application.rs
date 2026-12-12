//! High-level application facade consumed by the CLI and TUI.

use std::path::Path;

use forge_components::DefinitionRegistry;
use forge_domain::InstallationPlan;
use forge_system::{ArchSystemInspector, SystemInspector};

use crate::{ApplicationError, SetupPlanRequest, SetupPlanner};

/// Counts of the definitions in one validated registry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DefinitionSummary {
    pub profiles: usize,
    pub components: usize,
    pub presets: usize,
}

impl DefinitionSummary {
    pub fn total(self) -> usize {
        self.profiles + self.components + self.presets
    }
}

/// Shared application entry point for frontends.
///
/// The registry is already fully parsed and validated when passed to this
/// facade. Frontends do not receive provider handles and cannot bypass the
/// application planning workflow.
pub struct ForgeApplication<I> {
    definitions: DefinitionRegistry,
    setup_planner: SetupPlanner<I>,
}

impl<I> ForgeApplication<I>
where
    I: SystemInspector,
{
    pub fn new(definitions: DefinitionRegistry, inspector: I) -> Self {
        Self { definitions, setup_planner: SetupPlanner::new(inspector) }
    }

    /// Load and validate every definition under `definitions_root`.
    ///
    /// Loading is all-or-nothing: an invalid tree never produces a partially
    /// populated registry. The inspector is kept for later planning.
    pub fn load(
        definitions_root: impl AsRef<Path>,
        inspector: I,
    ) -> Result<Self, ApplicationError> {
        let definitions = DefinitionRegistry::load(definitions_root.as_ref())?;
        Ok(Self::new(definitions, inspector))
    }

    /// Counts of the profiles, components and presets in the loaded registry.
    pub fn definition_summary(&self) -> DefinitionSummary {
        DefinitionSummary {
            profiles: self.definitions.profiles().count(),
            components: self.definitions.components().count(),
            presets: self.definitions.presets().count(),
        }
    }

    /// Build a read-only Setup plan from the selected profile identifiers.
    pub fn create_setup_plan(
        &self,
        request: SetupPlanRequest,
    ) -> Result<InstallationPlan, ApplicationError> {
        self.setup_planner.plan(&self.definitions, request)
    }
}

impl ForgeApplication<ArchSystemInspector> {
    /// Build the local facade with the Arch inspector.
    pub fn local(definitions_root: impl AsRef<Path>) -> Result<Self, ApplicationError> {
        Self::load(definitions_root, ArchSystemInspector::default())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use forge_domain::{SystemSnapshot, TargetContext};
    use forge_system::{InspectionScope, SystemError};

    use super::*;

    struct FakeInspector {
        snapshot: SystemSnapshot,
    }

    impl FakeInspector {
        fn new(snapshot: SystemSnapshot) -> Self {
            Self { snapshot }
        }
    }

    impl SystemInspector for FakeInspector {
        fn inspect(
            &self,
            _target: &TargetContext,
            _scope: &InspectionScope,
        ) -> Result<SystemSnapshot, SystemError> {
            Ok(self.snapshot.clone())
        }
    }

    fn temp_definitions() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir()
            .join(format!("forge-core-application-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("profiles")).expect("profiles");
        fs::create_dir_all(root.join("components")).expect("components");
        fs::create_dir_all(root.join("presets")).expect("presets");
        fs::write(
            root.join("profiles/workstation.toml"),
            "schema_version = 1\nid = \"workstation\"\nname = \"Workstation\"\ncomponents = [\"base\"]\n",
        )
        .expect("profile fixture");
        fs::write(
            root.join("components/base.toml"),
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\npackages = [\"git\"]\n",
        )
        .expect("component fixture");
        fs::write(
            root.join("presets/desktop.toml"),
            "schema_version = 1\nid = \"desktop\"\nname = \"Desktop\"\n",
        )
        .expect("preset fixture");
        root
    }

    fn facade(root: &Path) -> ForgeApplication<FakeInspector> {
        ForgeApplication::load(root, FakeInspector::new(SystemSnapshot::default()))
            .expect("application")
    }

    #[test]
    fn load_summarizes_every_definition_kind() {
        let root = temp_definitions();
        let application = facade(&root);
        let summary = application.definition_summary();

        assert_eq!(summary.profiles, 1);
        assert_eq!(summary.components, 1);
        assert_eq!(summary.presets, 1);
        assert_eq!(summary.total(), 3);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn load_rejects_a_missing_definition_root() {
        let root = temp_definitions();
        let missing = root.join("does-not-exist");
        let error = ForgeApplication::load(&missing, FakeInspector::new(SystemSnapshot::default()))
            .err()
            .expect("missing root must fail");

        assert!(matches!(error, ApplicationError::Definitions(_)));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn load_rejects_invalid_definitions_without_partial_results() {
        let root = temp_definitions();
        fs::write(
            root.join("profiles/workstation.toml"),
            "schema_version = 1\nid = \"workstation\"\nname = \"Workstation\"\ncomponents = [\"missing\"]\n",
        )
        .expect("replace profile fixture");

        let error = ForgeApplication::load(&root, FakeInspector::new(SystemSnapshot::default()))
            .err()
            .expect("invalid definitions must fail");
        assert!(matches!(error, ApplicationError::Definitions(_)));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn planning_still_uses_the_injected_inspector() {
        let root = temp_definitions();
        let observed = SystemSnapshot {
            os: None,
            packages: vec![forge_domain::PackageObservation {
                name: forge_domain::PackageName::new("git").expect("package"),
                installed: false,
                version: None,
            }],
            services: vec![],
        };
        let application =
            ForgeApplication::load(&root, FakeInspector::new(observed)).expect("application");
        let plan = application
            .create_setup_plan(SetupPlanRequest {
                plan_id: forge_domain::PlanId::new("setup-test").expect("plan id"),
                target: TargetContext::setup("/", None).expect("target"),
                profiles: vec![forge_domain::ProfileId::new("workstation").expect("profile")],
            })
            .expect("plan");

        assert_eq!(plan.operations.len(), 1);
        assert_eq!(plan.selected_profiles.len(), 1);
        let _ = fs::remove_dir_all(root);
    }
}
