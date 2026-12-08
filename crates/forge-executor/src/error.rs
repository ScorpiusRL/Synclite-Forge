//! Structured errors for the execution lifecycle.

use forge_domain::{OperationStatus, RunId};
use thiserror::Error;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExecutionError {
    #[error("operation {0} does not exist in this run")]
    OperationNotFound(String),
    #[error("operation {0} is not pending")]
    OperationNotPending(String),
    #[error("run is blocked by operation {operation} in state {status:?}")]
    RunBlocked { operation: String, status: OperationStatus },
    #[error("operation {operation} cannot start before dependency {dependency} succeeds")]
    DependencyNotSucceeded { operation: String, dependency: String },
    #[error("operation {running} is already running; cannot start {requested}")]
    OperationAlreadyRunning { running: String, requested: String },
    #[error("operation {operation} is not currently running")]
    OperationNotRunning { operation: String },
    #[error("operation {operation} cannot transition from {from:?} to {to:?}")]
    InvalidTransition { operation: String, from: OperationStatus, to: OperationStatus },
    #[error("operation {0} cannot succeed without a satisfied verification result")]
    VerificationRequired(String),
    #[error(
        "verification for operation {verification_operation} does not match operation {operation}"
    )]
    VerificationOperationMismatch { operation: String, verification_operation: String },
    #[error("run {0} already exists")]
    RunAlreadyExists(RunId),
    #[error("run {0} does not exist in the store")]
    RunNotFound(RunId),
    #[error("run {0} is already complete")]
    RunAlreadyCompleted(RunId),
    #[error("run store lock was poisoned")]
    StorePoisoned,
}
