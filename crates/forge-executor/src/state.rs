//! In-memory run lifecycle and storage abstraction.

use std::{collections::BTreeMap, sync::Mutex};

use forge_domain::{
    ApprovedPlan, OperationId, OperationResult, OperationStatus, PlanFingerprint, PlanId, RunId,
    RunReport, VerificationOutcome, VerificationResult,
};

use crate::ExecutionError;

/// A deterministic execution session for one already-approved plan.
///
/// This type manages lifecycle state only. It does not invoke system tools or
/// mutate the target. Concrete dispatch is intentionally withheld until the
/// privilege and provider mutation contracts are accepted.
#[derive(Debug, Clone)]
pub struct ExecutionSession {
    run_id: RunId,
    plan_id: PlanId,
    fingerprint: PlanFingerprint,
    requires_reboot: bool,
    dependencies: BTreeMap<OperationId, Vec<OperationId>>,
    results: Vec<OperationResult>,
}

impl ExecutionSession {
    pub fn new(plan: &ApprovedPlan, run_id: RunId) -> Self {
        let installation_plan = plan.plan();
        let dependencies = installation_plan
            .operations
            .iter()
            .map(|operation| (operation.id.clone(), operation.depends_on.clone()))
            .collect();
        let results = installation_plan
            .operations
            .iter()
            .map(|operation| OperationResult {
                operation_id: operation.id.clone(),
                status: OperationStatus::Pending,
                verification: None,
                message: None,
            })
            .collect();

        Self {
            run_id,
            plan_id: installation_plan.id.clone(),
            fingerprint: installation_plan.fingerprint.clone(),
            requires_reboot: installation_plan.requires_reboot,
            dependencies,
            results,
        }
    }

    pub fn run_id(&self) -> &RunId {
        &self.run_id
    }

    pub fn start(&mut self, operation_id: &OperationId) -> Result<(), ExecutionError> {
        if self.is_complete() {
            return Err(ExecutionError::RunAlreadyCompleted(self.run_id.clone()));
        }
        if let Some(blocker) = self.results.iter().find(|result| {
            matches!(
                result.status,
                OperationStatus::Failed
                    | OperationStatus::RequiresReboot
                    | OperationStatus::NeedsUserAction
            )
        }) {
            return Err(ExecutionError::RunBlocked {
                operation: blocker.operation_id.to_string(),
                status: blocker.status,
            });
        }
        let index = self.index_of(operation_id)?;
        let current = self.results[index].status;
        if current != OperationStatus::Pending {
            return Err(ExecutionError::OperationNotPending(operation_id.to_string()));
        }
        if let Some(running) =
            self.results.iter().find(|result| result.status == OperationStatus::Running)
        {
            return Err(ExecutionError::OperationAlreadyRunning {
                running: running.operation_id.to_string(),
                requested: operation_id.to_string(),
            });
        }
        if let Some(dependencies) = self.dependencies.get(operation_id) {
            for dependency in dependencies {
                let dependency_index = self.index_of(dependency)?;
                if self.results[dependency_index].status != OperationStatus::Succeeded {
                    return Err(ExecutionError::DependencyNotSucceeded {
                        operation: operation_id.to_string(),
                        dependency: dependency.to_string(),
                    });
                }
            }
        }
        self.results[index].status = OperationStatus::Running;
        Ok(())
    }

    pub fn finish(
        &mut self,
        operation_id: &OperationId,
        status: OperationStatus,
        verification: Option<VerificationResult>,
        message: Option<String>,
    ) -> Result<(), ExecutionError> {
        let index = self.index_of(operation_id)?;
        if self.results[index].status != OperationStatus::Running {
            return Err(ExecutionError::OperationNotRunning {
                operation: operation_id.to_string(),
            });
        }
        if !matches!(
            status,
            OperationStatus::Succeeded
                | OperationStatus::Skipped
                | OperationStatus::Failed
                | OperationStatus::RequiresReboot
                | OperationStatus::NeedsUserAction
        ) {
            return Err(ExecutionError::InvalidTransition {
                operation: operation_id.to_string(),
                from: OperationStatus::Running,
                to: status,
            });
        }
        if let Some(result) = &verification {
            if result.operation_id != *operation_id {
                return Err(ExecutionError::VerificationOperationMismatch {
                    operation: operation_id.to_string(),
                    verification_operation: result.operation_id.to_string(),
                });
            }
        }
        if status == OperationStatus::Succeeded
            && verification
                .as_ref()
                .is_none_or(|result| result.outcome != VerificationOutcome::Satisfied)
        {
            return Err(ExecutionError::VerificationRequired(operation_id.to_string()));
        }
        self.results[index] =
            OperationResult { operation_id: operation_id.clone(), status, verification, message };
        Ok(())
    }

    pub fn report(&self) -> RunReport {
        let reboot_required = self.requires_reboot
            || self.results.iter().any(|result| result.status == OperationStatus::RequiresReboot);
        RunReport {
            run_id: self.run_id.clone(),
            plan_id: self.plan_id.clone(),
            plan_fingerprint: self.fingerprint.clone(),
            results: self.results.clone(),
            reboot_required,
            completed: self.is_complete(),
        }
    }

    fn index_of(&self, operation_id: &OperationId) -> Result<usize, ExecutionError> {
        self.results
            .iter()
            .position(|result| result.operation_id == *operation_id)
            .ok_or_else(|| ExecutionError::OperationNotFound(operation_id.to_string()))
    }

    fn is_complete(&self) -> bool {
        // Only operations that reached a successful terminal state count toward
        // completion. Failed, RequiresReboot and NeedsUserAction keep the run
        // incomplete, so a finishing operation can never report a successful
        // run.
        self.results.iter().all(|result| {
            matches!(result.status, OperationStatus::Succeeded | OperationStatus::Skipped)
        })
    }
}

/// Storage contract for run reports. Persistent encoding belongs to this crate.
pub trait RunStore: Send + Sync {
    /// Insert a new run without replacing an existing run with the same ID.
    fn create(&self, report: &RunReport) -> Result<(), ExecutionError>;
    /// Persist a checkpoint for a run that was previously created.
    fn save(&self, report: &RunReport) -> Result<(), ExecutionError>;
    fn load(&self, run_id: &RunId) -> Result<Option<RunReport>, ExecutionError>;
}

#[derive(Debug, Default)]
pub struct InMemoryRunStore {
    reports: Mutex<BTreeMap<RunId, RunReport>>,
}

impl RunStore for InMemoryRunStore {
    fn create(&self, report: &RunReport) -> Result<(), ExecutionError> {
        let mut reports = self.reports.lock().map_err(|_| ExecutionError::StorePoisoned)?;
        if reports.contains_key(&report.run_id) {
            return Err(ExecutionError::RunAlreadyExists(report.run_id.clone()));
        }
        reports.insert(report.run_id.clone(), report.clone());
        Ok(())
    }

    fn save(&self, report: &RunReport) -> Result<(), ExecutionError> {
        let mut reports = self.reports.lock().map_err(|_| ExecutionError::StorePoisoned)?;
        if !reports.contains_key(&report.run_id) {
            return Err(ExecutionError::RunNotFound(report.run_id.clone()));
        }
        reports.insert(report.run_id.clone(), report.clone());
        Ok(())
    }

    fn load(&self, run_id: &RunId) -> Result<Option<RunReport>, ExecutionError> {
        let reports = self.reports.lock().map_err(|_| ExecutionError::StorePoisoned)?;
        Ok(reports.get(run_id).cloned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn poisoned_store_reports_error_instead_of_panicking() {
        let store = InMemoryRunStore::default();
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = store.reports.lock().expect("lock the store");
            panic!("intentionally poison the store mutex");
        }));
        assert!(poisoned.is_err(), "the poisoning closure must unwind");

        let run_id = RunId::new("run-poisoned").expect("valid run id");
        assert_eq!(store.load(&run_id), Err(ExecutionError::StorePoisoned));
    }
}
