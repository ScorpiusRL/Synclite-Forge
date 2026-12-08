#![allow(clippy::expect_used)]

use forge_domain::{
    ApprovedPlan, ExecutionMode, InstallationPlan, Operation, OperationId, OperationKind,
    OperationRisk, OperationTarget, PackageName, PlanAssumption, PlanFingerprint, PlanId,
    PrivilegeRequirement, RunId, ServiceName, TargetContext, UserApproval, VerificationOutcome,
    VerificationResult, OperationStatus,
};
use forge_executor::{ExecutionError, ExecutionEventKind, ExecutionRunner, InMemoryRunStore, RunStore};

fn approved_plan() -> ApprovedPlan {
    let install_id = OperationId::new("install-base").expect("valid operation id");
    let service_id = OperationId::new("enable-sshd").expect("valid operation id");
    let mut plan = InstallationPlan {
        id: PlanId::new("setup-plan").expect("valid plan id"),
        mode: ExecutionMode::Setup,
        target: TargetContext::setup("/", None).expect("valid target"),
        selected_profiles: vec![],
        selected_components: vec![],
        operations: vec![
            Operation {
                id: install_id,
                component: None,
                summary: "Install base package".into(),
                kind: OperationKind::InstallPackages {
                    packages: vec![PackageName::new("openssh").expect("valid package")],
                },
                target: OperationTarget::TargetSystem,
                risk: OperationRisk::Moderate,
                privilege: PrivilegeRequirement::Elevated,
                depends_on: vec![],
            },
            Operation {
                id: service_id,
                component: None,
                summary: "Enable SSH service".into(),
                kind: OperationKind::SetServiceEnabled {
                    service: ServiceName::new("sshd.service").expect("valid service"),
                    enabled: true,
                },
                target: OperationTarget::TargetSystem,
                risk: OperationRisk::Moderate,
                privilege: PrivilegeRequirement::Elevated,
                depends_on: vec![OperationId::new("install-base").expect("valid operation id")],
            },
        ],
        warnings: vec![],
        assumptions: vec![PlanAssumption { description: "Test-only plan".into() }],
        requires_reboot: false,
        fingerprint: PlanFingerprint::from_sha256_hex("0".repeat(64)).expect("valid placeholder"),
    };
    plan.recompute_fingerprint();
    ApprovedPlan::new(plan.clone(), UserApproval::confirm(plan.fingerprint.clone()))
        .expect("approved plan")
}

fn verification(id: &str) -> VerificationResult {
    VerificationResult {
        operation_id: OperationId::new(id).expect("valid operation id"),
        outcome: VerificationOutcome::Satisfied,
        details: Some("test backend confirmed desired state".into()),
    }
}

#[test]
fn dependency_must_succeed_before_dependent_operation_starts() {
    let plan = approved_plan();
    let (mut runner, _) = ExecutionRunner::new(
        &plan,
        RunId::new("run-1").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    let error = runner
        .start(&OperationId::new("enable-sshd").expect("valid id"))
        .expect_err("dependency is pending");
    assert!(matches!(error, ExecutionError::DependencyNotSucceeded { .. }));
}

#[test]
fn runner_requires_verification_and_persists_terminal_report() {
    let plan = approved_plan();
    let (mut runner, started) = ExecutionRunner::new(
        &plan,
        RunId::new("run-2").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    assert_eq!(started[0].kind, ExecutionEventKind::RunStarted);

    let install = OperationId::new("install-base").expect("valid id");
    runner.start(&install).expect("start install");
    let missing_verification = runner.finish(&install, OperationStatus::Succeeded, None, None);
    assert!(matches!(missing_verification, Err(ExecutionError::VerificationRequired(_))));

    runner
        .finish(&install, OperationStatus::Succeeded, Some(verification("install-base")), None)
        .expect("verified install");
    let service = OperationId::new("enable-sshd").expect("valid id");
    runner.start(&service).expect("start service");
    let events = runner
        .finish(&service, OperationStatus::Succeeded, Some(verification("enable-sshd")), None)
        .expect("verified service");
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        ExecutionEventKind::RunFinished { completed: true }
    )));
    assert!(runner.report().completed);
    assert_eq!(runner.report().results.len(), 2);
}

#[test]
fn in_memory_store_round_trips_reports() {
    let plan = approved_plan();
    let (runner, _) = ExecutionRunner::new(
        &plan,
        RunId::new("run-3").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    let store = InMemoryRunStore::default();
    let report = runner.report();
    store.create(&report).expect("create report");
    assert_eq!(store.load(&report.run_id).expect("load report"), Some(report.clone()));
    assert!(matches!(store.create(&report), Err(ExecutionError::RunAlreadyExists(_))));
}

#[test]
fn unknown_operations_are_rejected() {
    let plan = approved_plan();
    let (mut runner, _) = ExecutionRunner::new(
        &plan,
        RunId::new("run-4").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    let error = runner
        .start(&OperationId::new("not-in-plan").expect("valid id"))
        .expect_err("unknown operation");
    assert!(matches!(error, ExecutionError::OperationNotFound(_)));
}

#[test]
fn empty_approved_plan_finishes_immediately() {
    let mut plan = approved_plan().into_plan();
    plan.operations.clear();
    plan.recompute_fingerprint();
    let approved = ApprovedPlan::new(
        plan.clone(),
        UserApproval::confirm(plan.fingerprint.clone()),
    )
    .expect("approved empty plan");
    let (runner, events) = ExecutionRunner::new(
        &approved,
        RunId::new("run-empty").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    assert!(runner.report().completed);
    assert!(matches!(
        events.last().map(|event| &event.kind),
        Some(ExecutionEventKind::RunFinished { completed: true })
    ));
}

#[test]
fn session_allows_only_one_running_operation() {
    let plan = approved_plan();
    let (mut runner, _) = ExecutionRunner::new(
        &plan,
        RunId::new("run-single-flight").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    runner
        .start(&OperationId::new("install-base").expect("valid id"))
        .expect("start first operation");
    let error = runner
        .start(&OperationId::new("enable-sshd").expect("valid id"))
        .expect_err("second operation cannot run concurrently");
    assert!(matches!(error, ExecutionError::OperationAlreadyRunning { .. }));
}

#[test]
fn failure_blocks_following_operations_until_recovery_is_defined() {
    let plan = approved_plan();
    let (mut runner, _) = ExecutionRunner::new(
        &plan,
        RunId::new("run-failed").expect("valid run id"),
        InMemoryRunStore::default(),
    )
    .expect("runner");
    let install = OperationId::new("install-base").expect("valid id");
    runner.start(&install).expect("start install");
    runner
        .finish(&install, OperationStatus::Failed, None, Some("simulated failure".into()))
        .expect("record failure");

    let error = runner
        .start(&OperationId::new("enable-sshd").expect("valid id"))
        .expect_err("failed run must not continue");
    assert!(matches!(error, ExecutionError::RunBlocked { .. }));
}
