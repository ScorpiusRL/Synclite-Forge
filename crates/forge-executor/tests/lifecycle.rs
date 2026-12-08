#![allow(clippy::expect_used)]

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use forge_domain::{
    ApprovedPlan, ExecutionMode, InstallationPlan, Operation, OperationId, OperationKind,
    OperationRisk, OperationStatus, OperationTarget, PlanAssumption, PlanFingerprint, PlanId,
    PrivilegeRequirement, RunId, RunReport, ServiceName, TargetContext, UserApproval,
    VerificationOutcome, VerificationResult,
};
use forge_executor::{
    ExecutionError, ExecutionEvent, ExecutionEventKind, ExecutionRunner, InMemoryRunStore, RunStore,
};

fn id(value: &str) -> OperationId {
    OperationId::new(value).expect("valid operation id")
}

fn run_id(value: &str) -> RunId {
    RunId::new(value).expect("valid run id")
}

fn operation(operation_id: &str, depends_on: &[&str]) -> Operation {
    Operation {
        id: id(operation_id),
        component: None,
        summary: format!("Test operation {operation_id}"),
        kind: OperationKind::SetServiceEnabled {
            service: ServiceName::new(format!("{operation_id}.service"))
                .expect("valid service name"),
            enabled: true,
        },
        target: OperationTarget::TargetSystem,
        risk: OperationRisk::Moderate,
        privilege: PrivilegeRequirement::Elevated,
        depends_on: depends_on.iter().map(|dependency| id(dependency)).collect(),
    }
}

fn plan_with(operations: Vec<Operation>) -> ApprovedPlan {
    let mut plan = InstallationPlan {
        id: PlanId::new("setup-plan").expect("valid plan id"),
        mode: ExecutionMode::Setup,
        target: TargetContext::setup("/", None).expect("valid target"),
        selected_profiles: vec![],
        selected_components: vec![],
        operations,
        warnings: vec![],
        assumptions: vec![PlanAssumption { description: "Test-only plan".into() }],
        requires_reboot: false,
        fingerprint: PlanFingerprint::from_sha256_hex("0".repeat(64)).expect("valid placeholder"),
    };
    plan.recompute_fingerprint();
    ApprovedPlan::new(plan.clone(), UserApproval::confirm(plan.fingerprint.clone()))
        .expect("approved plan")
}

fn approved_plan() -> ApprovedPlan {
    plan_with(vec![operation("install-base", &[]), operation("enable-sshd", &["install-base"])])
}

fn verification(operation_id: &str, outcome: VerificationOutcome) -> VerificationResult {
    VerificationResult {
        operation_id: id(operation_id),
        outcome,
        details: Some("test backend reported verification".into()),
    }
}

fn satisfied(operation_id: &str) -> VerificationResult {
    verification(operation_id, VerificationOutcome::Satisfied)
}

fn runner(
    plan: &ApprovedPlan,
    value: &str,
) -> (ExecutionRunner<InMemoryRunStore>, Vec<ExecutionEvent>) {
    ExecutionRunner::new(plan, run_id(value), InMemoryRunStore::default()).expect("runner")
}

/// Test store that can be inspected through a clone and can fail checkpoints.
#[derive(Clone, Default)]
struct SharedStore {
    runs: Arc<Mutex<BTreeMap<RunId, RunReport>>>,
    fail_saves: Arc<AtomicBool>,
}

impl SharedStore {
    fn fail_saves(&self) {
        self.fail_saves.store(true, Ordering::SeqCst);
    }

    fn allow_saves(&self) {
        self.fail_saves.store(false, Ordering::SeqCst);
    }
}

impl RunStore for SharedStore {
    fn create(&self, report: &RunReport) -> Result<(), ExecutionError> {
        let mut runs = self.runs.lock().expect("store lock");
        if runs.contains_key(&report.run_id) {
            return Err(ExecutionError::RunAlreadyExists(report.run_id.clone()));
        }
        runs.insert(report.run_id.clone(), report.clone());
        Ok(())
    }

    fn save(&self, report: &RunReport) -> Result<(), ExecutionError> {
        if self.fail_saves.load(Ordering::SeqCst) {
            return Err(ExecutionError::StorePoisoned);
        }
        let mut runs = self.runs.lock().expect("store lock");
        if !runs.contains_key(&report.run_id) {
            return Err(ExecutionError::RunNotFound(report.run_id.clone()));
        }
        runs.insert(report.run_id.clone(), report.clone());
        Ok(())
    }

    fn load(&self, run_id: &RunId) -> Result<Option<RunReport>, ExecutionError> {
        let runs = self.runs.lock().expect("store lock");
        Ok(runs.get(run_id).cloned())
    }
}

#[test]
fn session_is_bound_to_the_approved_plan() {
    let plan = approved_plan();
    let (runner, _) = runner(&plan, "run-binding");
    let report = runner.report();
    assert_eq!(report.run_id, run_id("run-binding"));
    assert_eq!(report.plan_id, plan.plan().id);
    assert_eq!(report.plan_fingerprint, plan.plan().fingerprint);
    assert!(report.results.iter().all(|result| result.status == OperationStatus::Pending));
}

#[test]
fn two_independent_operations_run_sequentially() {
    let plan = plan_with(vec![operation("install-base", &[]), operation("enable-sshd", &[])]);
    let (mut runner, _) = runner(&plan, "run-independent");

    runner.start(&id("install-base")).expect("start first");
    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("finish first");
    assert!(!runner.report().completed);

    runner.start(&id("enable-sshd")).expect("start second");
    let events = runner
        .finish(
            &id("enable-sshd"),
            OperationStatus::Succeeded,
            Some(satisfied("enable-sshd")),
            None,
        )
        .expect("finish second");

    assert!(runner.report().completed);
    assert!(
        events.iter().any(|event| matches!(
            &event.kind,
            ExecutionEventKind::RunFinished { completed: true }
        ))
    );
}

#[test]
fn all_multiple_dependencies_must_succeed() {
    let plan = plan_with(vec![
        operation("install-base", &[]),
        operation("install-tools", &[]),
        operation("enable-sshd", &["install-base", "install-tools"]),
    ]);
    let (mut runner, _) = runner(&plan, "run-multi-deps");

    let error = runner.start(&id("enable-sshd")).expect_err("both dependencies are pending");
    assert!(matches!(error, ExecutionError::DependencyNotSucceeded { .. }));

    runner.start(&id("install-base")).expect("start base");
    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("finish base");
    let error = runner.start(&id("enable-sshd")).expect_err("tools are still pending");
    assert!(matches!(
        &error,
        ExecutionError::DependencyNotSucceeded { dependency, .. }
            if dependency.as_str() == "install-tools"
    ));

    runner.start(&id("install-tools")).expect("start tools");
    runner
        .finish(
            &id("install-tools"),
            OperationStatus::Succeeded,
            Some(satisfied("install-tools")),
            None,
        )
        .expect("finish tools");
    runner.start(&id("enable-sshd")).expect("all dependencies succeeded");
}

#[test]
fn dependent_does_not_start_after_failed_dependency() {
    let plan = approved_plan();
    let (mut runner, _) = runner(&plan, "run-failed-dep");
    runner.start(&id("install-base")).expect("start base");
    runner
        .finish(
            &id("install-base"),
            OperationStatus::Failed,
            None,
            Some("simulated failure".into()),
        )
        .expect("record failure");

    let error = runner.start(&id("enable-sshd")).expect_err("failed run is paused");
    assert!(matches!(
        &error,
        ExecutionError::RunBlocked { operation, status }
            if operation.as_str() == "install-base" && *status == OperationStatus::Failed
    ));
}

#[test]
fn dependent_does_not_start_after_skipped_dependency() {
    let plan = approved_plan();
    let (mut runner, _) = runner(&plan, "run-skipped-dep");
    runner.start(&id("install-base")).expect("start base");
    runner.finish(&id("install-base"), OperationStatus::Skipped, None, None).expect("skip base");

    let error = runner
        .start(&id("enable-sshd"))
        .expect_err("a skipped dependency does not satisfy a dependent");
    assert!(matches!(
        &error,
        ExecutionError::DependencyNotSucceeded { dependency, .. }
            if dependency.as_str() == "install-base"
    ));
}

#[test]
fn completed_operation_is_not_started_again() {
    let plan = plan_with(vec![operation("install-base", &[]), operation("enable-sshd", &[])]);
    let (mut runner, _) = runner(&plan, "run-repeat");
    runner.start(&id("install-base")).expect("start");
    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("finish");

    let error =
        runner.start(&id("install-base")).expect_err("a Succeeded operation cannot run again");
    assert!(matches!(error, ExecutionError::OperationNotPending(_)));
}

#[test]
fn finished_run_rejects_further_starts() {
    let plan = plan_with(vec![operation("install-base", &[])]);
    let (mut runner, _) = runner(&plan, "run-finished");
    runner.start(&id("install-base")).expect("start");
    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("finish");
    assert!(runner.report().completed);

    let error = runner.start(&id("install-base")).expect_err("a completed run rejects starts");
    assert!(matches!(error, ExecutionError::RunAlreadyCompleted(_)));
}

#[test]
fn finishing_a_non_running_operation_is_rejected() {
    let plan = approved_plan();
    let (mut runner, _) = runner(&plan, "run-not-running");
    let error = runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect_err("operation was never started");
    assert!(matches!(error, ExecutionError::OperationNotRunning { .. }));
}

#[test]
fn verification_for_a_different_operation_is_rejected() {
    let plan = plan_with(vec![operation("install-base", &[]), operation("enable-sshd", &[])]);
    let (mut runner, _) = runner(&plan, "run-mismatch");
    runner.start(&id("install-base")).expect("start");

    let error = runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("enable-sshd")),
            None,
        )
        .expect_err("verification for another operation must not count");
    assert!(matches!(
        &error,
        ExecutionError::VerificationOperationMismatch {
            operation,
            verification_operation,
        } if operation.as_str() == "install-base"
            && verification_operation.as_str() == "enable-sshd"
    ));
    assert_eq!(
        runner.report().results[0].status,
        OperationStatus::Running,
        "a rejected finish must not change the operation state"
    );

    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("matching verification succeeds");
}

#[test]
fn unsatisfied_and_unknown_verification_cannot_succeed() {
    let plan = plan_with(vec![operation("install-base", &[])]);
    let (mut runner, _) = runner(&plan, "run-verification");
    runner.start(&id("install-base")).expect("start");

    for outcome in [VerificationOutcome::Unsatisfied, VerificationOutcome::Unknown] {
        let error = runner
            .finish(
                &id("install-base"),
                OperationStatus::Succeeded,
                Some(verification("install-base", outcome)),
                None,
            )
            .expect_err("only Satisfied verification may produce Succeeded");
        assert!(matches!(error, ExecutionError::VerificationRequired(_)));
        assert_eq!(
            runner.report().results[0].status,
            OperationStatus::Running,
            "a rejected finish must not change the operation state"
        );
    }

    let missing = runner
        .finish(&id("install-base"), OperationStatus::Succeeded, None, None)
        .expect_err("missing verification must not produce Succeeded");
    assert!(matches!(missing, ExecutionError::VerificationRequired(_)));

    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("satisfied verification succeeds");
}

#[test]
fn failed_final_operation_does_not_report_success() {
    let plan = plan_with(vec![operation("install-base", &[])]);
    let (mut runner, _) = runner(&plan, "run-failed-final");
    runner.start(&id("install-base")).expect("start");
    let events = runner
        .finish(
            &id("install-base"),
            OperationStatus::Failed,
            None,
            Some("simulated failure".into()),
        )
        .expect("record failure");

    assert!(!runner.report().completed);
    assert!(
        events.iter().all(|event| !matches!(&event.kind, ExecutionEventKind::RunFinished { .. })),
        "a failed run must not emit a completion event"
    );
}

#[test]
fn needs_user_action_keeps_report_incomplete_and_paused() {
    let plan = plan_with(vec![operation("install-base", &[])]);
    let (mut runner, _) = runner(&plan, "run-user-action");
    runner.start(&id("install-base")).expect("start");
    let events = runner
        .finish(
            &id("install-base"),
            OperationStatus::NeedsUserAction,
            None,
            Some("manual step required".into()),
        )
        .expect("record user action");

    assert!(!runner.report().completed);
    assert!(
        events.iter().all(|event| !matches!(&event.kind, ExecutionEventKind::RunFinished { .. })),
        "an interrupted run must not emit a completion event"
    );

    let error = runner.start(&id("install-base")).expect_err("paused run rejects starts");
    assert!(matches!(
        &error,
        ExecutionError::RunBlocked { status, .. }
            if *status == OperationStatus::NeedsUserAction
    ));
}

#[test]
fn requires_reboot_is_reported_and_pauses_run() {
    let plan = plan_with(vec![operation("install-base", &[])]);
    let (mut runner, _) = runner(&plan, "run-reboot");
    runner.start(&id("install-base")).expect("start");
    let events = runner
        .finish(&id("install-base"), OperationStatus::RequiresReboot, None, None)
        .expect("record reboot");

    let report = runner.report();
    assert!(report.reboot_required);
    assert!(!report.completed);
    assert!(
        events.iter().all(|event| !matches!(&event.kind, ExecutionEventKind::RunFinished { .. })),
        "a reboot-pending run must not emit a completion event"
    );

    let error = runner.start(&id("install-base")).expect_err("reboot-pending run rejects starts");
    assert!(matches!(
        &error,
        ExecutionError::RunBlocked { status, .. }
            if *status == OperationStatus::RequiresReboot
    ));
}

#[test]
fn checkpoint_failure_reverts_start_transition() {
    let plan = approved_plan();
    let store = SharedStore::default();
    let observer = store.clone();
    let (mut runner, _) =
        ExecutionRunner::new(&plan, run_id("run-checkpoint-start"), store).expect("runner");
    let before = runner.report();

    observer.fail_saves();
    let error = runner.start(&id("install-base")).expect_err("checkpoint failure aborts the start");
    assert_eq!(error, ExecutionError::StorePoisoned);
    assert_eq!(runner.report(), before, "in-memory state must be reverted");
    assert_eq!(
        observer.load(&run_id("run-checkpoint-start")).expect("load"),
        Some(before),
        "the persisted report must stay unchanged"
    );

    observer.allow_saves();
    runner.start(&id("install-base")).expect("start succeeds once the store recovers");
}

#[test]
fn checkpoint_failure_reverts_finish_transition() {
    let plan = plan_with(vec![operation("install-base", &[])]);
    let store = SharedStore::default();
    let observer = store.clone();
    let (mut runner, _) =
        ExecutionRunner::new(&plan, run_id("run-checkpoint-finish"), store).expect("runner");
    runner.start(&id("install-base")).expect("start");
    let running = runner.report();

    observer.fail_saves();
    let error = runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect_err("checkpoint failure aborts the finish");
    assert_eq!(error, ExecutionError::StorePoisoned);
    assert_eq!(runner.report(), running, "in-memory state must be reverted to Running");
    assert_eq!(
        observer.load(&run_id("run-checkpoint-finish")).expect("load"),
        Some(running),
        "the persisted report must stay unchanged"
    );

    observer.allow_saves();
    runner
        .finish(
            &id("install-base"),
            OperationStatus::Succeeded,
            Some(satisfied("install-base")),
            None,
        )
        .expect("finish succeeds once the store recovers");
}

#[test]
fn duplicate_run_identifier_is_rejected_without_overwriting() {
    let plan = approved_plan();
    let store = SharedStore::default();
    let second_attempt = store.clone();
    let observer = store.clone();
    let (first, _) =
        ExecutionRunner::new(&plan, run_id("run-duplicate"), store).expect("first runner");
    let original = observer.load(&run_id("run-duplicate")).expect("load").expect("stored report");
    assert_eq!(original, first.report());

    let error = ExecutionRunner::new(&plan, run_id("run-duplicate"), second_attempt)
        .err()
        .expect("a duplicate run id must be rejected");
    assert!(matches!(error, ExecutionError::RunAlreadyExists(_)));
    assert_eq!(
        observer.load(&run_id("run-duplicate")).expect("load"),
        Some(original),
        "the existing report must not be overwritten"
    );
}

#[test]
fn checkpoint_for_an_unknown_run_is_rejected() {
    let plan = approved_plan();
    let store = SharedStore::default();
    let report = RunReport {
        run_id: run_id("run-ghost"),
        plan_id: plan.plan().id.clone(),
        plan_fingerprint: plan.plan().fingerprint.clone(),
        results: vec![],
        reboot_required: false,
        completed: false,
    };

    assert!(matches!(store.save(&report), Err(ExecutionError::RunNotFound(_))));
    assert_eq!(store.load(&run_id("run-ghost")).expect("load"), None);
}

#[test]
fn empty_approved_plan_finishes_immediately() {
    let plan = plan_with(vec![]);
    let (runner, events) = runner(&plan, "run-empty");

    assert!(runner.report().completed);
    assert_eq!(events.len(), 2);
    assert!(matches!(&events[0].kind, ExecutionEventKind::RunStarted));
    assert!(matches!(&events[1].kind, ExecutionEventKind::RunFinished { completed: true }));
}

#[test]
fn in_memory_store_round_trips_reports() {
    let plan = approved_plan();
    let (runner, _) = runner(&plan, "run-store");
    let store = InMemoryRunStore::default();
    let report = runner.report();

    store.create(&report).expect("create report");
    assert_eq!(store.load(&report.run_id).expect("load report"), Some(report.clone()));
    assert!(matches!(store.create(&report), Err(ExecutionError::RunAlreadyExists(_))));
    assert_eq!(store.save(&report), Ok(()));
}

#[test]
fn unknown_operations_are_rejected() {
    let plan = approved_plan();
    let (mut runner, _) = runner(&plan, "run-unknown");
    let error = runner.start(&id("not-in-plan")).expect_err("unknown operation");
    assert!(matches!(error, ExecutionError::OperationNotFound(_)));
}

#[test]
fn session_allows_only_one_running_operation() {
    let plan = plan_with(vec![operation("install-base", &[]), operation("enable-sshd", &[])]);
    let (mut runner, _) = runner(&plan, "run-single-flight");
    runner.start(&id("install-base")).expect("start first operation");
    let error =
        runner.start(&id("enable-sshd")).expect_err("second operation cannot run concurrently");
    assert!(matches!(error, ExecutionError::OperationAlreadyRunning { .. }));
}
