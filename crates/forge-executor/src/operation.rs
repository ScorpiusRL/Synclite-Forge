//! Structured execution events shared by CLI and TUI adapters.

use forge_domain::{OperationId, OperationStatus, RunId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionEventKind {
    RunStarted,
    OperationStarted,
    OperationFinished {
        status: OperationStatus,
    },
    /// Emitted only when every operation reached a successful terminal state
    /// (`Succeeded` or `Skipped`). Paused runs never produce this event.
    RunFinished {
        completed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionEvent {
    pub run_id: RunId,
    pub operation_id: Option<OperationId>,
    pub kind: ExecutionEventKind,
}
