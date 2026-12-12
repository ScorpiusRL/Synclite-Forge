//! Application workflows shared by CLI and TUI frontends.
//!
//! Frontends depend only on this crate. Definition loading, read-only
//! inspection and planning are application use cases; provider handles, TOML
//! DTOs and execution internals stay behind this boundary.

pub mod application;
pub mod error;
pub mod inspection;
pub mod planning;

pub use application::{DefinitionSummary, ForgeApplication};
pub use error::ApplicationError;
pub use inspection::{InspectionRequest, PackageSelection, SystemApplication};
pub use planning::{SetupPlanRequest, SetupPlanner};

// Canonical domain values that frontends need to describe requests and render
// plans/observations. They are re-exported here so a frontend does not depend
// on `forge-domain` directly.
pub use forge_domain::{
    ComponentId, InstallationPlan, OperatingSystemInfo, Operation, OperationId, OperationKind,
    OperationRisk, OperationTarget, PackageName, PackageObservation, PlanAssumption,
    PlanFingerprint, PlanId, PlanWarning, PrivilegeRequirement, ProfileId, ServiceName,
    ServiceObservation, SystemSnapshot, TargetContext,
};
