//! High-level application facade consumed by the CLI and TUI.

use forge_components::DefinitionRegistry;
use forge_domain::InstallationPlan;
use forge_system::SystemInspector;

use crate::{ApplicationError, SetupPlanRequest, SetupPlanner};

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
        Self {
            definitions,
            setup_planner: SetupPlanner::new(inspector),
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
