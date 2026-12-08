# Synclite Forge — Execution lifecycle

**Status:** Initial non-mutating lifecycle scaffold

## Purpose

`forge-executor` owns the lifecycle of a run after `forge-core` has produced an `ApprovedPlan`. It must never accept raw TOML, profile paths, or an unapproved `InstallationPlan`.

The first implementation deliberately separates lifecycle correctness from system mutation. It provides:

- an `ExecutionSession` initialized only from `ApprovedPlan`;
- guarded transitions from Pending to Running and then to a terminal/waiting status;
- dependency checks before an operation can start;
- a requirement for a matching, satisfied verification before an operation is marked Succeeded;
- structured run and operation events;
- an in-memory `RunStore` implementation for tests and early integration;
- a sequential `ExecutionRunner` that persists each state transition.

## Safety boundary

This scaffold does **not** dispatch package, file, or service operations. A caller/test backend must explicitly report operation outcomes. It does not invoke processes, request privileges, or mutate the target.

Real dispatch remains blocked until:

1. D-011's privilege boundary is specified and accepted;
2. mutating provider traits are designed with explicit target and least-privilege contracts;
3. file writes satisfy D-013 with descriptor-relative containment, race resistance, and run-specific backups;
4. package-manager locking and service mutation semantics are tested;
5. verification and recovery behavior are defined for each operation kind.

No successful provider return may be treated as proof of the desired state; a verified Succeeded transition requires a matching `VerificationResult` with `Satisfied`.

## Lifecycle invariants

- A run is bound to the exact plan ID and fingerprint from its `ApprovedPlan`.
- At most one operation may be Running in a session.
- An operation can start only while Pending.
- Every declared dependency must already be Succeeded; Skipped, Failed, RequiresReboot and NeedsUserAction do not satisfy dependencies.
- Failed, RequiresReboot and NeedsUserAction pause the run; later operations cannot start until a recovery/resume policy exists.
- A Succeeded result requires verification for the same operation ID; a verification result for a different operation ID is rejected.
- Unknown operation IDs and invalid transitions are errors.
- A run ID is created once and cannot overwrite an existing report; subsequent saves update only that run.
- State is persisted after each transition. If saving fails, the in-memory transition is reverted.
- An empty approved plan completes immediately and emits both RunStarted and RunFinished.
- Only Succeeded and Skipped operations count toward completion. A run with a Failed, RequiresReboot or NeedsUserAction operation stays incomplete and paused, and never emits RunFinished.
- Run reports are domain values; persistent serialization and migrations remain owned by `forge-executor`.

## Deliberately deferred

- Concrete pacman/systemd/filesystem dispatch.
- Privilege elevation and helper process.
- Persistent run-store implementation and retention policy.
- Resume/reconciliation after process interruption.
- Retry policies, cancellation and rollback.
- Full Install and storage operations.
