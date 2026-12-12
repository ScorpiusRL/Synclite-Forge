# Synclite Forge — Crate Interface Contract

**Status:** Accepted interface baseline for the initial implementation  
**Last reviewed:** 2026-12-07  
**Scope:** Public contracts between the seven Rust workspace crates

This document turns the responsibilities in [WORKSPACE.md](WORKSPACE.md) into implementable boundaries. It defines which crate owns each concept, which direction data travels, and what the public API of each layer is allowed to do.

The signatures below are interface sketches: names and minor field details may be refined while implementing a crate, but ownership, dependency direction, side-effect boundaries and safety guarantees are normative. A change to those guarantees requires an architecture decision update.

This document defines the normative contract and records which parts are implemented. The implementation status below is updated alongside each crate milestone.

---

## 1. Design rules

1. **Domain types cross crate boundaries.** Crates exchange validated domain values, not TOML documents, terminal widgets, raw process output or untyped maps.
2. **One owner per responsibility.** A concept has one authoritative crate. Other crates may use it, but must not reimplement it.
3. **Dependencies point inward.** Frontends call the application layer; the application layer orchestrates domain and infrastructure crates.
4. **Definitions never perform actions.** Loading and validating a profile cannot inspect or mutate the host system.
5. **Plans are data, execution is a separate capability.** Planning is read-only. The executor receives a validated and explicitly approved plan.
6. **Every system mutation is typed and targeted.** A provider receives a known operation and an explicit target context. It never evaluates a command string from a manifest.
7. **Errors remain structured.** Each crate owns its error type and preserves lower-level errors as sources.
8. **The first implementation is synchronous.** Long-running TUI workflows run outside the rendering loop; an async runtime is not introduced without a demonstrated need.

---

## 2. Dependency graph

The allowed workspace dependency graph is:

```text
forge-cli ─────────┐
                  ├──> forge-core ───> forge-domain
forge-tui ────────┘         │
                            ├──> forge-components ───> forge-domain
                            ├──> forge-system ───────> forge-domain
                            └──> forge-executor ─────> forge-system
                                                      └──> forge-domain
```

The graph is intentionally aligned with the current `Cargo.toml` files.

| Crate | May depend on workspace crates | Must not depend on |
|---|---|---|
| `forge-domain` | None | Every other workspace crate |
| `forge-components` | `forge-domain` | `forge-core`, `forge-system`, `forge-executor`, frontends |
| `forge-system` | `forge-domain` | `forge-core`, `forge-components`, `forge-executor`, frontends |
| `forge-executor` | `forge-domain`, `forge-system` | `forge-core`, `forge-components`, frontends |
| `forge-core` | All four inner crates | `forge-cli`, `forge-tui` |
| `forge-cli` | `forge-core` | Direct provider/executor use |
| `forge-tui` | `forge-core` | Direct provider/executor use |

A dependency in the forbidden direction is not solved by adding another workspace dependency. Move the shared abstraction to `forge-domain` when it is a true domain concept, or expose a narrow port from the infrastructure crate that owns the capability.

---

## 3. Ownership map

| Concept | Authoritative owner | Contract |
|---|---|---|
| IDs, profile/component/preset model, target model | `forge-domain` | Canonical, validated values; no I/O |
| Desired/observed state, operation, plan, approval, results | `forge-domain` | Shared business vocabulary |
| TOML schema, parsing, migrations, definition registry | `forge-components` | TOML becomes domain values here |
| Linux/Arch inspection and system provider interfaces/adapters | `forge-system` | Explicit system capabilities and target-aware operations |
| Operation ordering, lifecycle, checkpoints and run persistence | `forge-executor` | Applies approved typed operations |
| Use cases, dependency resolution, planning and approval orchestration | `forge-core` | Single application API for all frontends |
| Argument parsing and terminal output for commands | `forge-cli` | Thin command-line adapter |
| Screens, navigation, prompts and progress presentation | `forge-tui` | Thin interactive adapter |

### Canonical model rule

A struct representing a Forge concept must be defined once in `forge-domain`. For example, `ProfileId` must not be redefined separately in `forge-components` and `forge-core`.

A crate may define private transport or persistence structs when it owns that boundary. Those structs must be converted to/from canonical domain values before crossing the boundary.

---

## 4. Crate contracts

### 4.1 `forge-domain` — shared language and invariants

**Owns**

- Strongly typed IDs: `ProfileId`, `ComponentId`, `PresetId`, `OperationId`, `PlanId`, `RunId`.
- Canonical `Profile`, `ComponentDefinition` and `InstallationPreset` values.
- `ExecutionMode` and `TargetContext`.
- Hardware, operating-system and observed-state models.
- Desired-state models and component dependency/conflict declarations.
- Typed `Operation`, `OperationKind`, risk and privilege classifications.
- `InstallationPlan`, plan fingerprint, approval data and `ApprovedPlan`.
- Run state, operation result, verification result and report models.
- Domain validation errors and invariant checks.

**Must not do**

- Read files, parse TOML or access environment variables.
- Spawn processes or call Linux/Arch APIs.
- Write files, install packages or manage services.
- Depend on any other workspace crate.
- Contain TUI presentation strings as a substitute for structured state.

**Target contract**

Every plan has an explicit target. The domain model distinguishes at least:

- `Setup`: the already installed system is the target.
- `FullInstall`: the Live environment and the installed target root are distinct.

The target context carries explicit roots and, when applicable, the selected target user/home. An operation identifies its intended scope (for example target system, target home, Live environment or a specific block device). A provider must never guess a root from the current working directory or silently substitute the Live root for the installed target.

The domain checks semantic invariants. Filesystem canonicalization, symlink checks and containment enforcement belong to `forge-system`, immediately before a filesystem operation.

**Public surface (illustrative)**

```rust
pub struct ProfileId(/* validated stable identifier */);
pub struct ComponentId(/* validated stable identifier */);

pub enum ExecutionMode {
    Setup,
    FullInstall,
}

pub struct TargetContext {
    // Explicit mode, target root, optional Live root and target user.
}

pub enum OperationTarget {
    TargetSystem,
    TargetHome,
    LiveEnvironment,
    BlockDevice(/* stable device identity */),
}

pub struct Operation {
    // ID, typed kind, target, risk, privilege, dependencies,
    // preconditions and verification specification.
}

pub struct InstallationPlan {
    // ID, mode, target, selected definitions, ordered operations,
    // warnings, assumptions and deterministic fingerprint.
}

pub struct ApprovedPlan {
    // A plan paired with approval bound to its exact fingerprint.
}
```

Constructors for IDs and target contexts must validate inputs. Fields that could bypass invariants should not be freely mutable from other crates. Domain errors describe invalid values or impossible state transitions, not failures to run an OS command.

Stable identifiers use ASCII alphanumerics plus `-`, `_` and `.`, must start and end with an alphanumeric character, and are length-limited so that empty values, `..` and option-like names are impossible. `PackageName` follows Arch package naming rules. Target roots and target homes are absolute, UTF-8, lexically normalized and may not contain `..`. Managed relative paths (desired files and deployment operations) are relative to a declared root and may not be absolute or contain `..`. These are lexical checks only; symlink resolution and real containment checks remain in `forge-system` immediately before I/O.

`UserApproval` records a confirmation decision at the application trust boundary. The domain verifies that it is bound to the exact plan fingerprint, but it cannot prove that a human actually reviewed the plan. Only `forge-core` may create one, and only after explicit user confirmation.

The domain crate remains independent from TOML and terminal presentation. It should not expose manifest-specific DTOs. It owns the versioned canonical SHA-256 fingerprint calculation for approval-relevant plan fields; ApprovedPlan recomputes and verifies that digest before accepting an approval.

### 4.2 `forge-components` — definition boundary

**Owns**

- Versioned TOML DTOs for profiles, components and installation presets.
- TOML parsing and schema/version validation.
- Conversion from parsed documents to canonical `forge-domain` models.
- Definition migrations, duplicate-ID checks and registry construction.
- An immutable in-memory `DefinitionRegistry`.

**Does not own**

- Dependency resolution for a selected installation.
- Current-system inspection or desired-vs-observed comparison.
- Plan generation, operation execution or system mutation.
- Runtime decisions about a disk, user, privilege or target root.

**Public surface (illustrative)**

```rust
pub struct DefinitionRegistry { /* validated definitions */ }

impl DefinitionRegistry {
    pub fn load(root: &Path) -> Result<Self, DefinitionError>;

    pub fn profile(&self, id: &ProfileId) -> Option<&Profile>;
    pub fn component(&self, id: &ComponentId) -> Option<&ComponentDefinition>;
    pub fn preset(&self, id: &PresetId) -> Option<&InstallationPreset>;
}
```

The actual TOML DTO structs stay private to this crate unless there is a concrete tooling use case for exporting a schema. Other crates consume the resulting domain values, not deserialized TOML structs.

**Definition layout (implemented)**

`DefinitionRegistry::load(root)` treats `root` as the definition root and reads exactly three directories, matching the repository layout in [ARCHITECTURE.md](ARCHITECTURE.md):

```text
<root>/
├── profiles/*.toml
├── components/*.toml
└── presets/*.toml
```

All three directories are required. Only regular `*.toml` files directly inside them are read; other entries are ignored and the tree is not walked recursively. Entries are visited in sorted order. Every path is canonicalized and must resolve inside the canonical root before the file is opened, and a `.toml` entry that resolves to a directory is rejected. These checks run once, immediately before reading; they do not replace the runtime containment checks that `forge-system` performs before a filesystem operation.

**Document schema (version 1)**

Every document declares `schema_version`. This build accepts only `1` and rejects any other value with `DefinitionError::UnsupportedSchemaVersion` instead of reinterpreting the document with the current rules. Unknown fields are rejected at every level, so a newer document cannot silently lose declarations.

```toml
# profiles/minimal.toml
schema_version = 1
id = "minimal"
name = "Minimal"
description = "Optional."
components = ["base", "shell"]
```

```toml
# components/shell.toml
schema_version = 1
id = "shell"
name = "Fish shell"
description = "Optional."
dependencies = ["base"]
conflicts = ["zsh"]

[desired_state]
packages = ["fish"]

[[desired_state.files]]
source = "files/fish/config.fish"
destination = ".config/fish/config.fish"

[[desired_state.services]]
name = "NetworkManager.service"
enabled = true
```

```toml
# presets/uefi-ext4.toml
schema_version = 1
id = "uefi-ext4"
name = "UEFI + ext4"
description = "Metadata only; partitioning is not implemented."
```

`desired_state` and each of its lists are optional and may be empty. `desired_state.files[].source` is repository-relative and `destination` is relative to the target root or target home selected by the plan; both are validated by `DesiredFile::new`. Packages, services and identifiers are created through their domain constructors. No field accepts a command, script, hook or executable, and no document may choose a disk, user or target root: those remain request-time decisions owned by `forge-core`.

**Integrity rules**

- Identifiers, package names, service names and managed paths are validated by domain constructors. Display names must be non-empty, trimmed, free of control characters and at most 200 characters.
- Identifiers are unique per definition kind; a duplicate error names both files involved.
- Repeated references are rejected: a profile listing the same component twice, or a component repeating a dependency, conflict or desired-state entry.
- A component may not depend on or conflict with itself.
- Every component referenced by a profile, and every declared dependency and conflict, must exist in the registry. References are checked after all documents are read, so file order cannot change the result.
- Loading is all-or-nothing: when any document fails, no registry is returned.

Loading fails clearly for unreadable files, malformed TOML, unsupported schema versions, invalid identifiers, duplicate definitions, unknown fields and invalid references.

The registry checks document structure and referential integrity. The application planner in `forge-core` resolves transitive dependencies, cycles, compatibility, conflicts and deterministic order for a particular request.

No manifest field may contain an unrestricted shell command or executable snippet.

### 4.3 `forge-system` — operating-system boundary

**Owns**

- Read-only Linux/Arch and hardware detection.
- Concrete adapters for supported system facilities.
- Narrow provider traits for packages, files, services and storage.
- Explicit target resolution and filesystem safety checks.
- Structured process invocation used internally by adapters.

**Core read interface (illustrative)**

```rust
pub trait SystemInspector: Send + Sync {
    fn inspect(
        &self,
        target: &TargetContext,
        scope: InspectionScope,
    ) -> Result<SystemSnapshot, SystemError>;
}
```

Inspection is read-only. Missing information is represented as unknown/unavailable, not silently converted to a negative fact. Hardware findings are advisory and never constitute permission to make a destructive change.

**Mutation capability interfaces (illustrative)**

```rust
pub trait PackageProvider: Send + Sync {
    fn installed(
        &self,
        target: &TargetContext,
    ) -> Result<PackageSnapshot, SystemError>;

    fn install(
        &self,
        target: &TargetContext,
        packages: &[PackageName],
    ) -> Result<ProviderActionResult, SystemError>;
}

pub trait FileProvider: Send + Sync {
    fn inspect(
        &self,
        target: &TargetContext,
        path: &ManagedPath,
    ) -> Result<FileObservation, SystemError>;

    fn deploy(
        &self,
        target: &TargetContext,
        request: &FileDeployment,
    ) -> Result<ProviderActionResult, SystemError>;
}

pub trait ServiceProvider: Send + Sync {
    fn inspect(
        &self,
        target: &TargetContext,
        service: &ServiceName,
    ) -> Result<ServiceObservation, SystemError>;

    fn set_enabled(
        &self,
        target: &TargetContext,
        service: &ServiceName,
        enabled: bool,
    ) -> Result<ProviderActionResult, SystemError>;
}
```

A separate `StorageProvider` is reserved for enumerating and changing block devices/filesystems in Full Install. It must not be used by Setup. Its destructive methods are implemented only after the storage identity and confirmation contract is specified and tested.

The system crate exposes a provider aggregate for dependency injection. Storage is unavailable until its implementation is deliberately supplied:

```rust
pub struct SystemProviders {
    pub packages: Arc<dyn PackageProvider>,
    pub files: Arc<dyn FileProvider>,
    pub services: Arc<dyn ServiceProvider>,
    pub storage: Option<Arc<dyn StorageProvider>>,
}
```

The provider set is injected into the executor. A provider can be replaced by a fake implementation in tests. Provider traits accept domain/request values and return structured results; they do not return human-oriented command output as the API.

**Process execution**

Only `forge-system` adapters may invoke OS processes. They construct executable + argument arrays with explicit environment and working directory where required. They must not concatenate manifest data into a shell command, call `sh -c` for convenience, or allow profiles to choose arbitrary executables.

The exact privilege mechanism remains deferred under D-011. The interface must therefore make privilege requirements explicit without assuming that the whole application runs as root.

**Implemented read-only surface**

- `SystemInspector::inspect(&TargetContext, &InspectionScope)` returns the canonical `SystemSnapshot`.
- `ArchSystemInspector` reads `/etc/os-release` (falling back to `/usr/lib/os-release`) and the target's pacman local database. Package inspection reads pacman metadata directly and does not invoke pacman.
- `InspectionScope` selects OS metadata, all packages, selected package names and explicitly requested services. An omitted OS field or package record remains unknown; it is not converted into a negative observation.
- `ResolvedTarget` canonicalizes the explicit root and checks existing path resolution against that root before returning a managed path. Existing symlinks that resolve outside the root are rejected. A symlink whose destination cannot be resolved, including a dangling link, is rejected with `SystemError::UnresolvedSymlink` because its containment cannot be proven. The current implementation is a read-only guard, not a race-free write primitive.
- `SystemProviders` injects package, file and service inspection capabilities. The local file provider returns metadata only. The systemd provider invokes the fixed `systemctl` executable with an argument vector only for the live host root; offline target service state remains unknown. Its output is captured, and exit codes plus the reported state are interpreted conservatively: only definite states become `Some(true)`/`Some(false)`, while unit-not-found and failed queries remain `None`. A missing `systemctl` executable is reported as `SystemError::Unavailable`.
- The current implementation does not probe hardware, inspect storage devices or mutate packages, files or services. Mutating adapters remain blocked until the privilege mechanism and operation safety rules are resolved under D-011, D-012 and D-013.

### 4.4 `forge-executor` — operation lifecycle

**Owns**

- Deterministic execution order for an approved plan.
- Operation state transitions and precondition checks.
- Dispatch from typed operation kinds to the matching system provider.
- Verification after an operation.
- Retry/resume policy and checkpoints.
- Run records, persistence abstraction and execution events.

**Accepts**

- `ApprovedPlan`, never raw TOML, a profile path or an unapproved plan.
- Injected system provider capabilities.
- A run-state store implementation.

**Does not own**

- User intent or UI confirmation.
- Profile parsing, dependency resolution or planning.
- Concrete pacman/filesystem/systemd command construction.
- Universal rollback guarantees.

**Public surface (illustrative)**

```rust
pub trait RunStore: Send + Sync {
    fn create_run(&self, record: &RunRecord) -> Result<(), StoreError>;
    fn save_checkpoint(&self, checkpoint: &RunCheckpoint) -> Result<(), StoreError>;
    fn load_run(&self, id: &RunId) -> Result<Option<RunRecord>, StoreError>;
}

pub struct Executor { /* providers + RunStore */ }

impl Executor {
    pub fn execute<F>(
        &self,
        plan: ApprovedPlan,
        emit: F,
    ) -> Result<RunReport, ExecutionError>
    where
        F: FnMut(ExecutionEvent);

    pub fn resume<F>(
        &self,
        id: &RunId,
        emit: F,
    ) -> Result<RunReport, ExecutionError>
    where
        F: FnMut(ExecutionEvent);
}
```

Execution begins by validating the approval/plan binding and target. For every operation it checks preconditions, records the transition, invokes the relevant provider, verifies the resulting state and persists a checkpoint. A provider success code alone is not proof that the desired state was achieved.

The first implementation executes operations sequentially in deterministic order. Parallel mutation is out of scope until ordering, locking and failure semantics are proven.

On failure, the executor records the failing operation and stops or follows that operation's explicit recovery policy. It does not claim that every prior operation can be rolled back. Resume re-inspects actual state before deciding whether an operation is already satisfied.

Persistence location and retention policy remain deferred. The `RunStore` abstraction allows an in-memory implementation for tests and a persistent implementation later without moving state ownership into the UI.

**Implemented non-mutating lifecycle scaffold:** `ExecutionSession` can only be created from `ApprovedPlan`; it records the exact plan ID/fingerprint, enforces one Running operation at a time, requires every dependency to be Succeeded before starting a dependent operation, and requires a matching `Satisfied` verification before recording Succeeded. Failed, RequiresReboot and NeedsUserAction pause further operation starts until a recovery policy exists. `ExecutionRunner` persists the initial report and each transition through `RunStore`, reverting an in-memory transition if saving fails. Structured `ExecutionEvent` values are emitted for run/operation lifecycle changes. `InMemoryRunStore` is available for tests. Run creation is distinct from checkpoint updates: duplicate run IDs are rejected rather than overwriting an earlier report, and checkpoint writes require an existing run. Empty approved plans complete immediately, while only Succeeded or Skipped operations count toward completion; failed, reboot-pending or user-action runs stay incomplete and emit no completion event. This is not yet a provider dispatcher: no package, file or service mutation is performed. Concrete dispatch remains blocked on D-011 and the D-013 filesystem safety contract. See [EXECUTION_MODEL.md](EXECUTION_MODEL.md).

### 4.5 `forge-core` — application API

**Owns**

- Application use cases shared by CLI and TUI.
- Profile/component selection validation.
- Transitive dependency resolution and deterministic topological ordering.
- Compatibility and conflict analysis.
- Desired-vs-observed comparison and read-only plan generation.
- Approval validation and orchestration of execution/verification.
- Application-level events and errors.

**Does not own**

- Terminal widgets or CLI argument parsing.
- TOML parsing internals.
- Concrete Linux command execution or direct filesystem mutation.
- Provider-specific command output parsing.

The core is the only public application surface used by frontends.

**Use cases**

```rust
pub struct ForgeApplication { /* registry, inspector, planner, executor */ }

impl ForgeApplication {
    pub fn validate_definitions(&self) -> Result<ValidationReport, ApplicationError>;

    pub fn inspect(
        &self,
        target: &TargetContext,
    ) -> Result<SystemSnapshot, ApplicationError>;

    pub fn create_plan(
        &self,
        request: PlanRequest,
    ) -> Result<InstallationPlan, ApplicationError>;

    pub fn approve_plan(
        &self,
        plan: InstallationPlan,
        confirmation: UserApproval,
    ) -> Result<ApprovedPlan, ApplicationError>;

    pub fn execute_plan<F>(
        &self,
        plan: ApprovedPlan,
        emit: F,
    ) -> Result<RunReport, ApplicationError>
    where
        F: FnMut(ApplicationEvent);

    pub fn resume_run<F>(
        &self,
        id: &RunId,
        emit: F,
    ) -> Result<RunReport, ApplicationError>
    where
        F: FnMut(ApplicationEvent);
}
```

The exact method signatures may be split into smaller service types if implementation demonstrates a real test or ownership benefit. The guarantee remains that the frontends receive one application-level API and do not reach around it to call providers.

**Implemented Setup planning surface (initial)**

The first forge-core planning API is intentionally narrower than the complete application sketch above:

```rust
pub struct SetupPlanRequest {
    pub plan_id: PlanId,
    pub target: TargetContext,
    pub profiles: Vec<ProfileId>,
}

let planner = SetupPlanner::new(inspector);
let plan = planner.plan(&registry, request)?;
```

- Only ExecutionMode::Setup is accepted; Full Install requests fail before inspection.
- Selected profiles are validated, sorted and expanded through transitive component dependencies. Dependencies are ordered deterministically; cycles and selected-component conflicts are rejected.
- Operations are emitted in component topological order. Package and service operations are grouped per component, so every operation of a prerequisite component precedes operations of dependent components. Each operation lists the operations of its transitive prerequisites in `depends_on`; a service operation also depends on the package operation of its own component.
- Generated operation identifiers are derived from deterministic topological positions, so they stay within the domain identifier limit even when a component identifier is already 128 characters.
- Desired packages and service enablement are compared with read-only observations from SystemInspector. Only known differences become typed operations. Unknown or missing observations produce warnings rather than being treated as an absent package or disabled service.
- Desired file entries are reported as deferred. The current schema does not declare an explicit file target scope, and the planner does not yet have content comparison; it therefore generates no file deployment operation.
- The resulting InstallationPlan is structurally validated and receives its canonical domain fingerprint. The workflow does not execute operations or create approval.
- Package and service operations are classified as moderate-risk, elevated operations targeting TargetSystem. This is a plan description only; no privileged adapter is available in this milestone.

**Implemented application facade (initial)**

The read-only application surface shared by the CLI and TUI is implemented as two small service types instead of the complete sketch above. This follows the split allowance stated earlier: the gap is real, and inspection has no dependency on a validated registry.

```rust
pub struct ForgeApplication<I> { /* validated registry + SetupPlanner<I> */ }

impl<I: SystemInspector> ForgeApplication<I> {
    pub fn new(definitions: DefinitionRegistry, inspector: I) -> Self;
    pub fn load(definitions_root: impl AsRef<Path>, inspector: I)
        -> Result<Self, ApplicationError>;
    pub fn definition_summary(&self) -> DefinitionSummary;
    pub fn create_setup_plan(&self, request: SetupPlanRequest)
        -> Result<InstallationPlan, ApplicationError>;
}

impl ForgeApplication<ArchSystemInspector> {
    pub fn local(definitions_root: impl AsRef<Path>) -> Result<Self, ApplicationError>;
}

pub struct SystemApplication<I> { /* inspector */ }

impl<I: SystemInspector> SystemApplication<I> {
    pub fn new(inspector: I) -> Self;
    pub fn inspect(&self, target: &TargetContext, request: &InspectionRequest)
        -> Result<SystemSnapshot, ApplicationError>;
}

impl SystemApplication<ArchSystemInspector> {
    pub fn local() -> Self;
}
```

- `DefinitionSummary` reports the profile, component and preset counts of a validated registry and their total. Loading remains all-or-nothing: an invalid tree returns `ApplicationError::Definitions` and no partial registry escapes.
- `InspectionRequest` selects OS metadata, a package selection (`None`, `All`, `Named`) and systemd units. Only requested observations are queried; unknown values stay unknown and are never converted into a negative fact by the application layer.
- `forge-core` re-exports the canonical domain values frontends need to describe requests and render results, so a frontend does not depend on `forge-domain` directly. Neither service exposes provider handles, TOML DTOs or executor internals.
- Provider errors, definition errors and planning failures stay structured in `ApplicationError`. File planning, explicit approval orchestration, executor integration and Full Install remain future work.

`create_plan` is read-only. `approve_plan` checks that the approval refers to the exact plan fingerprint. A changed target, selected definition, operation list or relevant plan input invalidates approval. Destructive storage operations also require a distinct confirmation naming the exact device and summarizing the actions; a generic "yes" is insufficient.

### 4.6 `forge-cli` — command-line adapter

**Owns**

- Clap argument and subcommand definitions.
- Conversion from CLI arguments into core request types.
- Human-readable text, JSON/report presentation if later supported.
- Exit codes and top-level application error presentation.

**Must not**

- Resolve dependencies or construct plans itself.
- Call `forge-system` providers or `forge-executor` directly.
- Run pacman, systemctl, mount, mkfs or other system commands.
- Bypass plan approval because a command is non-interactive.

If required choices or confirmations are absent, a non-interactive command fails safely and explains what input is missing.

**Implemented read-only commands**

```text
forge validate --definitions <PATH>
forge inspect  --target-root <PATH> [--all-packages | --package <NAME> ...] [--service <UNIT> ...]
forge plan     --definitions <PATH> --target-root <PATH> --profile <ID> ... [--plan-id <ID>]
```

- `validate` loads the complete definitions tree through `forge-core`, reports profile/component/preset counts and fails without producing a partial report.
- `inspect` performs a read-only inspection of an explicit target root. It never selects a root implicitly, never invokes a mutating command, and renders unknown observations as unknown.
- `plan` builds a read-only Setup plan from one or more profile identifiers and prints the profiles, components, operations, dependencies, risks, warnings, assumptions and canonical fingerprint. It states that nothing was applied. No approval is created and no execution is triggered.
- Exit code `0` means success, `1` an application or inspection failure, and `2` a usage error reported by Clap.
- `--plan-id` is a recorded identifier only; it does not select a target, user or disk. A missing `--target-root` or `--profile` is a usage error rather than an implicit default.
- Errors are printed as a context chain. Logs and diagnostics do not include secrets; no command writes to the target root in this milestone.

### 4.7 `forge-tui` — interactive adapter

**Owns**

- Ratatui rendering, navigation, local form/selection state.
- User prompts and explicit confirmations.
- Presentation of plans, warnings, execution events and reports.

**Must not**

- Contain business rules, dependency solvers or operation builders.
- Access providers, process execution or persistent run storage directly.
- Mutate system files or invoke privileged commands.

The TUI calls `forge-core` use cases. Since the initial APIs are synchronous, long-running work is performed on a worker thread; the UI thread remains responsible for rendering and input. Worker messages carry `ApplicationEvent` values back to the TUI. Do not introduce a runtime solely to keep the TUI responsive.

---

## 5. Shared operation and target contract

An operation is a domain value, not a string command. At minimum it carries:

- Stable `OperationId`.
- Typed `OperationKind` and its validated parameters.
- Explicit `OperationTarget`.
- Optional originating component ID.
- Human-readable summary for review (not executable content).
- Declared risk and privilege requirement.
- Operation dependencies.
- Preconditions and verification specification.
- Retry/resume classification.

Initial operation kinds include package installation, file backup/deployment, service enablement and supported system configuration. Storage operations, bootloader installation and base-system installation are future Full Install capabilities, not permission to implement destructive behavior in the Setup milestone.

A target context describes the environment for the entire plan, while each operation's target scope selects the part of that context it may touch. Both are checked by the provider. No operation may resolve its target implicitly.

The operation model must not include `command: String`, `script: String`, arbitrary shell fragments or an equivalent escape hatch.

---

## 6. End-to-end data flow

### Setup: initial safe workflow

```text
CLI / TUI
   |
   v
forge-core: validate request
   |                         forge-components
   |<------------------------ load validated registry
   |
   +------------------------> forge-system: read-only inspect
   |<------------------------ SystemSnapshot
   |
   +------------------------> resolve dependencies + conflicts
   |                         compare desired and observed state
   |<------------------------ InstallationPlan (read-only)
   |
   +------------------------> frontend displays plan
   |<------------------------ explicit user approval
   |
   +------------------------> forge-executor: execute ApprovedPlan
   |                              |
   |                              v
   |                         forge-system providers
   |                              |
   |                              v
   |                         verify + checkpoint
   |<------------------------ events + RunReport
   |
   v
CLI / TUI displays result
```

For the first milestone, this flow is limited to non-destructive Setup work: read-only inspection, definition validation, a small dependency graph, dry-run planning, file deployment into a temporary test root, verification and a report.

### Full Install

Full Install uses the same profile/component registry, domain model, planner and executor. It supplies a different `TargetContext` and additional storage/base-install providers. The Live root and installed target root remain distinct throughout the workflow. Disk selection and destructive storage confirmation are separate from software profile selection.

---

## 7. Events and progress

The executor emits structured `ExecutionEvent` values, for example:

- Run created or resumed.
- Operation started.
- Operation progress/log line (with sensitive data redacted).
- Operation completed, skipped, failed or waiting for user action.
- Verification result.
- Checkpoint saved.
- Run completed.

`forge-core` maps executor events to application-level `ApplicationEvent` values and may add planning/validation events. CLI and TUI format those events independently.

Events must identify the run and operation where applicable. They are data, not preformatted terminal escape sequences. Errors and logs must not contain secrets, private key contents or secret environment values.

---

## 8. Error boundaries

Each crate owns its error type:

| Crate | Error type | Examples |
|---|---|---|
| `forge-domain` | `DomainError` | Invalid ID, invalid target context, impossible state transition |
| `forge-components` | `DefinitionError` | File read, TOML parse, schema version, duplicate ID, invalid reference |
| `forge-system` | `SystemError` | Provider unavailable, command failed, target path unsafe, package manager locked |
| `forge-executor` | `ExecutionError` | Invalid approval, operation failed, verification failed, checkpoint/store failure |
| `forge-core` | `ApplicationError` | Invalid request, planning conflict, wrapped definition/system/execution failure |

Use `thiserror` for structured crate errors and preserve the original error as `source` where applicable. `anyhow` is allowed at the outer executable boundary for convenient reporting, but it must not replace typed errors in the libraries.

A lower-level error is not converted into a success-shaped value or an empty snapshot. The application may add context, but it must retain the underlying source and relevant operation/target IDs. User-facing text is produced by the frontends, not stored as the only meaning of an error.

---

## 9. Serialization and persistence boundaries

- TOML manifest DTOs and their Serde implementation belong to `forge-components`.
- Run-state persistence DTOs and their storage encoding belong to `forge-executor`.
- `forge-domain` remains free of TOML and storage-format concerns. Its values are the canonical in-memory model.
- `forge-core` does not serialize definitions or own run files.
- CLI/TUI do not read or write internal run-state files.

This means the TOML schema and the on-disk run format can evolve independently of the domain API. Any persistent format must be versioned and migrated explicitly. Secrets must be excluded or redacted before persistence.

---

## 10. Concurrency and blocking behavior

The first version uses synchronous provider and application interfaces. This keeps the core easy to test and avoids introducing an async runtime before there is a real requirement.

Long-running package, filesystem or installation workflows must not block TUI input/rendering. The TUI runs application work on a worker thread and receives events through a channel. CLI workflows may execute on the calling thread.

Providers and executor state must be safe to use according to their declared ownership model. The first executor is sequential; this does not imply that different independent Forge runs may concurrently mutate the same pacman database or target root. System-level locks and pacman lock handling remain mandatory.

---

## 11. Cargo dependency audit

The current manifests already express the intended workspace edges. The implementation should preserve them:

| Crate | Workspace dependencies | Important local dependencies |
|---|---|---|
| `forge-domain` | — | `thiserror`, `sha2` |
| `forge-components` | `forge-domain` | `serde`, `toml`, `thiserror` |
| `forge-system` | `forge-domain` | `thiserror`, `tracing` |
| `forge-executor` | `forge-domain`, `forge-system` | `thiserror`, `tracing`; add serialization dependency when persistent storage is implemented |
| `forge-core` | `forge-domain`, `forge-components`, `forge-system`, `forge-executor` | `thiserror`, `tracing` |
| `forge-cli` | `forge-core` | `clap`, `anyhow`, `tracing-subscriber` |
| `forge-tui` | `forge-core` | `ratatui`, `crossterm` |

Do not add dependencies merely to expose an interface. In particular, do not add an async runtime, database, privilege framework or plugin system during this boundary-definition step.

---

## 12. Implementation order and acceptance criteria

Implement the contracts in dependency order, not by building the UI first:

1. **`forge-domain`:** introduce IDs, target context, definition models, observed state, typed operations, plan and result types. Add invariant tests.
2. **`forge-components`:** implement TOML DTOs, parsing, validation, conversion and immutable registry. Add valid/invalid fixtures.
3. **`forge-system`:** implement read-only Setup inspection first, then target-safe file/package/service providers behind traits. Add fake providers and temporary-root tests.
4. **`forge-executor`:** implement sequential typed dispatch, lifecycle, events, verification and an in-memory run store. Do not implement destructive storage operations.
5. **`forge-core`:** implement definition validation, dependency resolution, read-only plan generation, plan approval and orchestration. Definition loading, read-only inspection and Setup planning are implemented; approval orchestration is not.
6. **`forge-cli`:** connect `validate`, `inspect` and `plan` to core use cases. Implemented as read-only adapters; execution and approval commands are not.
7. **`forge-tui`:** consume the same core API and display structured events.

The interface milestone is complete when:

- The allowed dependency graph is enforced by Cargo and has no cycles.
- No canonical domain type is duplicated in another crate.
- Definitions can be loaded and validated without system side effects.
- A fake inspector can produce a deterministic Setup plan.
- Approval fails when the plan fingerprint or target changes.
- The executor cannot be called with raw TOML or an unapproved plan.
- Fake providers can exercise execution, verification, failure and resume paths.
- File operations can be tested using a temporary target root without touching the host.
- CLI and TUI use the same core API and cannot call system providers directly.
- The workspace passes `cargo fmt`, `cargo check`, `cargo test` and `cargo clippy`.

---

## 13. Explicitly deferred

This contract does not silently settle the existing deferred architecture decisions. In particular, the following remain governed by `DECISIONS.md`:

- Privilege elevation mechanism.
- Exact persistent state/backup locations and retention.
- Storage layouts, filesystem combinations and bootloader details.
- Remote definition trust, signatures and downloads.
- Definition pinning and automatic upgrade policy.
- User-vs-system component schema details.
- AUR support.

When one of these capabilities is implemented, its additional interfaces must be specified and tested before enabling side effects.
