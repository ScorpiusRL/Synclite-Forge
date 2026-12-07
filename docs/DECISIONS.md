# Synclite Forge — Architecture Decisions

**Status:** Accepted baseline  
**Last reviewed:** 2026-12-07

This is the project's decision register. An accepted decision is binding unless superseded by a later recorded decision. Deferred topics are not silently decided by implementation defaults.

## Accepted decisions

### D-001 — Product scope and operating modes
**Accepted.** Forge targets Arch Linux and supports Full Install (bootable Live environment, prepare target, install Arch and apply profile) and Setup (inspect/configure an existing Arch installation without reinstalling). Both modes share domain models, component definitions, planning and execution abstractions; providers handle environment differences.

### D-002 — Identity and interfaces
**Accepted.** Product name: Synclite Forge. Initial user interface: TUI. A CLI is part of the foundation for diagnostics, automation and development. A GUI is out of scope for the initial version.

### D-003 — Languages
**Accepted.** Rust is the primary language. Bash is allowed only for small, auditable integrations with Arch tooling where a direct Rust implementation is not justified. Bash must not become a second orchestration layer.

### D-004 — Rust workspace
**Accepted baseline.** The initial workspace has seven crates: forge-domain, forge-components, forge-system, forge-executor, forge-core, forge-cli and forge-tui. Responsibilities and dependency direction are defined in [WORKSPACE.md](WORKSPACE.md). Boundaries may change only through documented architecture review.

### D-005 — Shared core
**Accepted.** CLI and TUI are frontends over shared application services. Neither frontend owns business rules, package operations, filesystem mutations or privileged execution.

### D-006 — Declarative definitions
**Accepted.** Profiles, components and installation presets are versioned TOML parsed through Serde. Definitions cannot contain arbitrary shell snippets or unrestricted command strings. Unsupported schema versions and unknown required fields fail validation.

### D-007 — Profile/component/preset separation
**Accepted.** A profile selects software components and options. A component describes reusable desired software/configuration state. An installation preset describes base OS and storage layout. Profile selection never implies disk selection or formatting permission.

### D-008 — Desired state and planning
**Accepted.** The planner compares desired and observed state and creates a deterministic, reviewable plan. Planning is read-only. Dry Run distinguishes known changes from estimates and uncertain effects.

### D-009 — Plan approval
**Accepted.** Approval is bound to exact plan content and target context. Relevant input changes invalidate approval. Destructive storage operations require a separate confirmation screen.

### D-010 — Typed execution
**Accepted.** The executor accepts typed, validated operations and approved plans, not raw TOML at execution time. Arbitrary manifest command strings are prohibited. Processes are invoked with structured argument arrays, not shell interpolation.

### D-011 — Least privilege
**Accepted.** Read-only inspection runs unprivileged whenever possible. Forge is not run as root by default. Privileged work is isolated behind a narrow, auditable boundary. The exact mechanism must be decided before the first privileged mutation.

### D-012 — Storage safety and platform baseline
**Accepted.** Setup never partitions or formats disks. Full Install never infers a target disk from device order, profile name or convenience defaults. Destructive actions require explicit device selection, fresh identity checks, a complete preview and separate confirmation. Ambiguous identity causes abort. Initial target: x86_64 + UEFI; legacy BIOS and other architectures are not promised.

### D-013 — Filesystem safety
**Accepted.** Managed paths are resolved relative to explicit roots. Path traversal, unexpected symlink traversal and writes outside the target root are prevented. Existing user data is backed up before replacement. Backups are run-specific and never silently overwritten.

### D-014 — Package management
**Accepted.** Official Arch repositories via pacman are the initial supported package source. Forge respects pacman locks and avoids concurrent transactions. Full upgrades are never implicit. AUR is excluded from the initial trusted execution path pending separate security and build-isolation design.

### D-015 — Secrets and logs
**Accepted.** Secrets are not committed in profiles, manifests, examples or logs. Structured logs redact secrets. Collection of paths and hardware identifiers is minimized and documented.

### D-016 — State, verification and recovery
**Accepted.** Each run records plan identity, target, operations, results, warnings and verification. Operations are idempotent where practical. Resume re-inspects actual state. Universal rollback is not promised; backups/checkpoints are preferred and irreversible actions are classified.

### D-017 — Testing
**Accepted.** Core logic is tested with unit tests, fake providers and temporary roots. Full Install destructive workflows are tested in disposable VMs with disposable virtual disks before real hardware. A personal disk is never a first-line test target.

### D-018 — First milestone
**Accepted.** First milestone is a non-destructive Setup prototype: CLI bootstrap, read-only inspection, TOML validation, a small dependency graph, dry-run planning, temporary-root file deployment, verification and a run report. Privileged mutation and Full Install follow only after these boundaries are proven.

## Deferred decisions

Resolve before implementing the affected capability.

| Topic | Current constraint | Resolve before |
|---|---|---|
| Privilege mechanism (sudo/helper/polkit) | Narrow boundary required; no mechanism selected | First privileged mutation |
| Filesystems and bootloader | UEFI target; exact combinations TBD | Storage implementation |
| Btrfs subvolume layout | Not in initial baseline | Btrfs preset |
| Live ISO configuration source | Bundle/download/user-supplied TBD | ISO profile delivery |
| Remote definition trust/signatures | Local repository definitions first | Remote profile support |
| Profile/component version pinning | Schema version exists; compatibility policy TBD | Automatic updates |
| User vs system component schema | Prefer shared schema with explicit target scope | First deployment to both scopes |
| State and backup retention | Persistent state required; exact paths/policy TBD | Persistent executor |
| Package upgrades | Never implicit; UX/recovery design TBD | Upgrade operation |
| License | No license selected; reuse rights not granted | Public distribution/contributions |

## Change control

1. Do not silently change an accepted decision in code.
2. A proposal states the current decision, rationale, migration impact, security implications and affected documents.
3. Record accepted changes with a new decision ID or explicit supersession.
4. Update architecture/workspace documents and tests in the same change.
5. Until accepted, implementation follows the latest accepted decision.


### D-019 — Crate interface ownership
**Accepted.** Public contracts are defined in [INTERFACES.md](INTERFACES.md). Canonical Forge values and invariants belong to `forge-domain`; TOML parsing/conversion belongs to `forge-components`; system capabilities and target-aware providers belong to `forge-system`; approved operation lifecycle and run state belong to `forge-executor`; use cases and orchestration belong to `forge-core`; CLI and TUI are adapters over core only. The dependency graph in the interface contract is binding.

### D-020 — Serialization boundaries
**Accepted.** TOML manifest DTOs and their Serde representation are owned by `forge-components`. Persistent run-state DTOs and their storage encoding are owned by `forge-executor`. `forge-domain` remains independent of TOML and persistence formats and is the canonical in-memory model. Format changes require explicit versioning/migration at the owning boundary.

### D-021 — Synchronous first-release interfaces
**Accepted.** Initial application and provider APIs are synchronous. Long-running TUI workflows run on a worker thread and report structured events to the UI. An async runtime is not introduced until an implementation requirement justifies it.


### D-022 — Canonical plan fingerprint verification
**Accepted.** The domain model owns the canonical SHA-256 fingerprint contract for approval-relevant plan data. The application layer creates the plan and obtains its fingerprint through the domain API; ApprovedPlan verifies both the user approval binding and the fingerprint against the complete plan before it can be constructed. This prevents a plan from being modified while retaining an earlier approval. The canonical encoding is versioned independently from manifest and persistence formats.
