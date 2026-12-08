//! Coordinates lifecycle transitions and persists each checkpoint.

use forge_domain::{
    ApprovedPlan, OperationId, OperationStatus, RunId, RunReport, VerificationResult,
};

use crate::{
    ExecutionError, ExecutionEvent, ExecutionEventKind,
    state::{ExecutionSession, RunStore},
};

/// Coordinates a single approved run without dispatching system mutations.
///
/// A future provider-backed dispatcher will be layered behind this lifecycle.
/// Until the D-011 privilege boundary is accepted, callers can only advance
/// state explicitly after an external/test backend reports an outcome.
pub struct ExecutionRunner<S> {
    session: ExecutionSession,
    store: S,
}

impl<S: RunStore> ExecutionRunner<S> {
    pub fn new(
        plan: &ApprovedPlan,
        run_id: RunId,
        store: S,
    ) -> Result<(Self, Vec<ExecutionEvent>), ExecutionError> {
        let session = ExecutionSession::new(plan, run_id);
        store.create(&session.report())?;
        let mut events = vec![ExecutionEvent {
            run_id: session.run_id().clone(),
            operation_id: None,
            kind: ExecutionEventKind::RunStarted,
        }];
        if session.report().completed {
            events.push(ExecutionEvent {
                run_id: session.run_id().clone(),
                operation_id: None,
                kind: ExecutionEventKind::RunFinished { completed: true },
            });
        }
        Ok((Self { session, store }, events))
    }

    pub fn start(
        &mut self,
        operation_id: &OperationId,
    ) -> Result<ExecutionEvent, ExecutionError> {
        let previous = self.session.clone();
        self.session.start(operation_id)?;
        if let Err(error) = self.store.save(&self.session.report()) {
            self.session = previous;
            return Err(error);
        }
        Ok(ExecutionEvent {
            run_id: self.session.run_id().clone(),
            operation_id: Some(operation_id.clone()),
            kind: ExecutionEventKind::OperationStarted,
        })
    }

    pub fn finish(
        &mut self,
        operation_id: &OperationId,
        status: OperationStatus,
        verification: Option<VerificationResult>,
        message: Option<String>,
    ) -> Result<Vec<ExecutionEvent>, ExecutionError> {
        let previous = self.session.clone();
        self.session.finish(operation_id, status, verification, message)?;
        let report = self.session.report();
        if let Err(error) = self.store.save(&report) {
            self.session = previous;
            return Err(error);
        }
        let mut events = vec![ExecutionEvent {
            run_id: self.session.run_id().clone(),
            operation_id: Some(operation_id.clone()),
            kind: ExecutionEventKind::OperationFinished { status },
        }];
        if report.completed {
            events.push(ExecutionEvent {
                run_id: self.session.run_id().clone(),
                operation_id: None,
                kind: ExecutionEventKind::RunFinished { completed: true },
            });
        }
        Ok(events)
    }

    pub fn report(&self) -> RunReport {
        self.session.report()
    }
}
