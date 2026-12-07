//! Errors for invalid domain values and state transitions.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid {kind} identifier: {value:?}")]
    InvalidIdentifier { kind: &'static str, value: String },

    #[error("invalid {kind}: {reason}")]
    InvalidValue { kind: &'static str, reason: String },

    #[error("invalid path {path:?}: {reason}")]
    InvalidPath { path: PathBuf, reason: String },

    #[error("invalid target context: {0}")]
    InvalidTargetContext(String),

    #[error("approval does not match the exact plan fingerprint")]
    ApprovalDoesNotMatchPlan,

    #[error("duplicate operation identifier: {0}")]
    DuplicateOperationId(String),

    #[error("operation {operation} has invalid dependency {dependency}")]
    InvalidOperationDependency { operation: String, dependency: String },
}
