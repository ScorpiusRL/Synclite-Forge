//! Structured failures at the application boundary.

use forge_components::DefinitionError;
use forge_domain::DomainError;
use forge_system::SystemError;

/// Errors returned by application use cases.
#[derive(Debug, thiserror::Error)]
pub enum ApplicationError {
    #[error(transparent)]
    Domain(#[from] DomainError),
    #[error(transparent)]
    Definitions(Box<DefinitionError>),
    #[error(transparent)]
    System(#[from] SystemError),
    #[error("Setup planning requires a Setup target context")]
    NotSetupMode,
    #[error("at least one profile must be selected")]
    NoProfilesSelected,
    #[error("profile {0:?} was not found")]
    UnknownProfile(String),
    #[error("component {0:?} was not found")]
    UnknownComponent(String),
    #[error("dependency cycle detected: {0}")]
    DependencyCycle(String),
    #[error("selected components conflict: {first:?} conflicts with {second:?}")]
    ComponentConflict { first: String, second: String },
    #[error("component {component:?} declares incompatible desired states for {kind} {name:?}")]
    DesiredStateConflict { component: String, kind: &'static str, name: String },
}

impl From<DefinitionError> for ApplicationError {
    fn from(error: DefinitionError) -> Self {
        // DefinitionError carries a TOML parser error and is much larger than
        // the other variants; keep ApplicationError small at every call site.
        Self::Definitions(Box::new(error))
    }
}
