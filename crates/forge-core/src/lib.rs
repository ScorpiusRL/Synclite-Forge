//! Application workflows shared by CLI and TUI frontends.

pub mod application;
pub mod error;
pub mod planning;

pub use application::ForgeApplication;
pub use error::ApplicationError;
pub use planning::{SetupPlanRequest, SetupPlanner};
