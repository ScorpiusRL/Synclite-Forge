# Synclite Forge — Architecture Specification

**Status:** Accepted architecture baseline; implementation is in progress  
**Target:** Arch Linux, x86_64 initially  
**Primary language:** Rust  
**Integration language:** Bash, limited to small, auditable integrations with Arch tooling  
**Initial interface:** Ratatui TUI

This document describes the intended design. It is not a claim that the features are already implemented or tested. Architectural changes should be reflected here as prototypes reveal constraints.

---

## 1. Vision and scope

Synclite Forge is a modular installer and configuration manager for creating reproducible Arch Linux systems.

It has two modes backed by one shared core:

- **Full Install:** boot a Forge Live environment, prepare a target disk, install base Arch Linux, configure the target root and apply a software profile.
- **Setup:** inspect and configure an existing Arch Linux installation without reinstalling the operating system.

The first personal environment is **Synclite Laptop**, based on an Arch Linux + Hyprland setup. The architecture must not assume every machine has identical hardware, software or desktop preferences.

### Goals

- Reproducible, reviewable system deployment.
- One component model shared by Full Install and Setup.
- Declarative TOML profiles and component manifests.
- Hardware and current-state detection.
- Dependency resolution and conflict detection.
- A plan/diff before changes are applied.
- Safe handling of disks, files, services and privileges.
- Structured logs, state persistence and post-operation verification.
- Incremental component installation and configuration updates.
- Testability without modifying the developer's host system.

### Initial non-goals

- Supporting every Linux distribution.
- Replacing pacman or Arch Linux installation tools.
- Being a general-purpose package manager.
- Unrestricted shell execution from TOML.
- Automatic installation of arbitrary AUR packages before a separate trust/build model exists.
- Guaranteed rollback of every possible operation.
- A GUI in the first version.

The initial target is Arch Linux on x86_64. UEFI is the primary Full Install target. BIOS/legacy boot, ARM, other distributions and complex multi-boot layouts are future compatibility work until explicitly tested.

---

## 2. Architectural principles

1. **One core, multiple frontends.** TUI and CLI are clients of the same application services.
2. **Desired state vs. execution.** Profiles describe the target; the planner determines required changes; the executor applies approved operations.
3. **Explicit side effects.** Every mutation is a typed operation with inputs, risk and verification.
4. **Least privilege.** Read-only inspection should not require root. Privileged work is narrow and explicit.
5. **No implicit destructive actions.** Disk formatting and partition changes require a dedicated review and confirmation.
6. **Idempotent where possible.** Re-running a component should converge toward the desired state without duplicating changes.
7. **Observable execution.** Every operation has an ID, status, logs and verification result.
8. **Safe failure, honest recovery.** Forge records progress and can resume safe operations; it does not promise universal rollback.
9. **Portable definitions.** Manifests must not contain machine-specific absolute paths or secrets.
10. **Testable boundaries.** Core logic should work with fake providers and temporary roots.

---

## 3. Modes and workflows

### 3.1 Full Install

Full Install runs from a bootable environment created with Archiso. The Live environment contains Forge and the Arch Linux tools required to install a target system.

~~~text
Boot Live USB
    |
Initialize Forge and inspect Live environment
    |
Detect hardware and enumerate storage
    |
Select installation preset and target disk
    |
Generate storage plan and show destructive effects
    |
Explicit confirmation
    |
Partition / format / mount target
    |
Install base system with pacstrap
    |
Generate fstab and configure target through arch-chroot
    |
Install bootloader, users, locale, networking and base services
    |
Apply shared profiles and components to target root
    |
Verify target system and write report
    |
Unmount and offer reboot
~~~

The first release should support a small number of well-tested storage layouts, not claim to support every possible partition scheme.

The Live root and target root are distinct values. Every filesystem, package and configuration operation must explicitly declare its target. A target-root operation must never silently fall back to the Live root.

### 3.2 Setup

Setup runs on an existing Arch Linux system.

~~~text
Launch Forge
    |
Read-only system and hardware inspection
    |
Load selected profile and component definitions
    |
Compare desired state with observed state
    |
Resolve dependencies and conflicts
    |
Generate ordered plan
    |
Show changes, risk and required privileges
    |
User approval
    |
Execute operations and persist progress
    |
Verify components and produce report
~~~

Setup must not repartition disks. If an operation requires a reboot, Forge records that requirement and explains why.

### 3.3 Shared component execution

Both modes use the same component metadata, dependency graph, planner and operation definitions. Environment-specific providers implement the differences: a package operation may target the current root in Setup or a mounted target root in Full Install.

---

## 4. Layered architecture

~~~text
+------------------------------------------------------+
| Frontends                                            |
| forge-tui                         forge-cli           |
+-------------------------------+----------------------+
                                |
+------------------------------------------------------+
| Application / Core                                    |
| Workflow orchestration | Plan API | State API         |
+------------------------------------------------------+
| Domain                                               |
| Profiles | Components | Dependencies | Operations    |
| Desired state | Observed state | Plan | Results       |
+------------------------------------------------------+
| Providers / Adapters                                 |
| Hardware | Arch system | Pacman | Files | Services   |
| Storage | Bootloader | Target root | Live environment|
+------------------------------------------------------+
| Operating system and Arch Linux tools                |
+------------------------------------------------------+
~~~

### Frontends

**forge-tui**
- Renders screens, forms, lists, progress and logs.
- Collects user choices and confirmations.
- Subscribes to application events.
- Does not execute pacman, mount, mkfs or privileged commands directly.

**forge-cli**
- Provides commands for inspection, validation, planning, applying and reporting.
- Supports non-interactive use only when all required decisions are explicitly supplied.
- Must not make destructive operations easier to trigger simply because the CLI is used.

### Application/Core

Coordinates workflows and exposes use cases such as:
- inspect_system
- load_profile
- validate_definitions
- resolve_dependencies
- generate_plan
- approve_plan
- execute_plan
- resume_run
- verify_system
- export_report

Core code should not depend on TUI widgets.

### Domain

Contains data structures and rules independent of terminal UI and concrete command execution:
- Profile and Component
- ComponentDependency
- ObservedSystemState
- DesiredSystemState
- Operation and OperationRisk
- InstallationPlan
- OperationResult
- RunState and VerificationResult

### Providers/adapters

Providers perform environment-specific work behind narrow interfaces:
- Arch package provider (pacman)
- Filesystem/configuration provider
- systemd service provider
- Hardware and OS detection provider
- Storage provider
- Target-root/arch-chroot provider
- Bootloader provider
- Archiso/Live environment adapter

Provider implementations return structured results and errors. Avoid parsing human-oriented command output when a stable machine-readable interface exists.

**Current implementation status:** `forge-system` now has a read-only `ArchSystemInspector`, canonical target-root resolution, pacman local-database inspection, managed-file metadata inspection and a live-host systemd status adapter. Target resolution rejects escaping, nested and unresolved symlinks, and systemd queries interpret exit codes and reported states conservatively. It does not yet inspect hardware or storage and exposes no mutating provider implementation. Offline systemd state is reported as unknown. These limits are intentional until the privilege boundary and storage/file mutation contracts are implemented. The first `forge-core` Setup planner now resolves profile dependencies, rejects cycles/conflicts, compares package and service state, and produces a deterministic fingerprinted read-only plan. Operations are emitted in component topological order and declare their transitive prerequisite operations in `depends_on`. `forge-executor` now has a non-mutating lifecycle scaffold: it accepts only `ApprovedPlan`, guards operation/dependency transitions, requires satisfied verification for success, emits structured events and stores reports in memory. It does not dispatch package, file or service mutations. File deployment, approval orchestration and concrete execution remain future work.

---

## 5. Rust workspace

Initial implemented workspace layout:

~~~text
synclite-forge/
├── Cargo.toml
├── crates/
│   ├── forge-cli/
│   ├── forge-core/
│   ├── forge-domain/
│   ├── forge-system/
│   ├── forge-components/
│   ├── forge-executor/
│   └── forge-tui/
├── profiles/
├── components/
├── presets/
├── iso/
├── scripts/
├── tests/
└── docs/
~~~

The initial seven-crate workspace is implemented. Its responsibilities and dependency rules are maintained in [WORKSPACE.md](WORKSPACE.md); public APIs, data flow and cross-crate contracts are specified in [INTERFACES.md](INTERFACES.md). Any future consolidation or split must be justified and recorded in [DECISIONS.md](DECISIONS.md).

| Crate | Responsibility |
|---|---|
| forge-cli | CLI entry point, argument parsing, output |
| forge-domain | Core types, validation rules and domain errors |
| forge-core | Application workflows, planning and orchestration |
| forge-system | System inspection and provider interfaces/implementations |
| forge-components | TOML loading, validation, profile and component registry |
| forge-executor | Operation scheduling, execution, persistence and events |
| forge-tui | Ratatui interface and interaction state |

Suggested libraries: Ratatui + Crossterm for TUI, Clap for CLI, Serde + TOML for definitions, thiserror for domain errors, anyhow at application boundaries, tracing for diagnostics. Keep dependencies small.

### Dependency direction

- Domain does not depend on frontends or concrete providers.
- TUI and CLI depend on application/core interfaces.
- Core depends on domain and provider traits, not concrete provider implementations where avoidable.
- Provider implementations depend on domain interfaces.
- Component loading converts TOML into validated domain structures.
- Executor receives a validated plan; it does not interpret arbitrary TOML at execution time.

---

## 6. Profiles, components and presets

These are three separate concepts.

### 6.1 Profile

A profile is a named selection of components and profile-level options. Examples: synclite-laptop, synclite-desktop and minimal.

A profile describes the software environment, not disk layout.

### 6.2 Component

A component is a reusable unit of desired state. Examples: base, hyprland, quickshell, sddm, fish, kitty, swaync, fonts, themes, development-tools, docker and tlp.

A component may declare:
- stable ID and display metadata
- schema/API version
- supported platforms and conditions
- dependencies on other components
- conflicts and ordering constraints
- packages from approved repositories
- managed files and deployment strategy
- service intentions
- typed post-install actions, if supported
- verification checks
- reboot requirements

A component must not assume a particular username or absolute home directory. Paths are resolved through a target context.

### 6.3 Installation preset

A preset describes how to prepare storage and install the base OS. Initial examples:
- UEFI + ext4
- UEFI + Btrfs
- UEFI + LUKS + Btrfs

Presets must declare exact partition and formatting behavior. They are reviewed independently from software profiles. Selecting a profile must never imply disk formatting.

### 6.4 Example profile

~~~toml
schema_version = 1

id = "synclite-laptop"
name = "Synclite Laptop"
description = "Personal laptop environment"
components = [
  "base",
  "hyprland",
  "quickshell",
  "sddm",
  "fish",
  "kitty",
  "swaync",
  "fonts",
  "themes",
  "tlp",
  "docker"
]
~~~

This is the implemented schema version 1. `forge-components` validates it strictly; only `schema_version = 1` is accepted.

### 6.5 Example component manifest

~~~toml
schema_version = 1

id = "hyprland"
name = "Hyprland"
description = "Wayland compositor and desktop environment"
dependencies = ["base-wayland"]
conflicts = []

[desired_state]
packages = [
  "hyprland",
  "xdg-desktop-portal-hyprland"
]

[[desired_state.files]]
source = "files/hypr"
destination = ".config/hypr"

[[desired_state.services]]
name = "sddm.service"
enabled = true
~~~

The manifest must not support arbitrary shell snippets in the initial schema. If custom actions become necessary, use typed operations or separately maintained, trusted scripts with explicit review and integrity checks. Fields the domain cannot represent yet (platform compatibility, deployment strategy, verification checks, reboot requirements) are not part of schema version 1.

### 6.6 Schema evolution

- Every profile, component and preset document declares `schema_version`.
- Unknown fields cause validation errors rather than being silently ignored.
- Unsupported schema versions are rejected instead of being interpreted with current rules.
- Migrations are explicit and testable.
- Component IDs are stable machine identifiers; display names may change.
- Version constraints and compatibility rules must be defined before automatic upgrades are introduced.

---

## 7. Dependency resolution and conflicts

Dependencies form a directed graph. The resolver must:
1. Load selected components.
2. Add transitive component dependencies.
3. Detect missing dependencies.
4. Detect dependency cycles.
5. Check compatibility conditions.
6. Detect declared conflicts.
7. Produce a deterministic topological order.
8. Explain why each component is included.

Component dependencies and package dependencies are distinct. A component dependency requires another Forge component; a package dependency requires a package installed by pacman. Forge should rely on pacman to resolve package-level dependencies rather than reimplementing its solver.

Conflicts should be explicit where possible. Examples include competing display managers, multiple components claiming the same managed path, or incompatible service configurations. Providers should also inspect current state for undeclared conflicts.

---

## 8. Desired state, observed state and planning

Forge uses three concepts:

- **Desired state:** what the selected profile and options request.
- **Observed state:** what system inspection currently detects.
- **Plan:** ordered operations needed to move from observed to desired state.

The planner is read-only. It may inspect packages, files, services and hardware, but must not mutate the system.

A plan should contain:
- plan ID and creation time
- operating mode and target root
- selected profile and component IDs
- ordered operations
- operation risk and privilege requirements
- expected changes
- warnings and unresolved decisions
- assumptions and compatibility findings
- whether a reboot is expected

### Dry Run

Dry Run generates and displays a plan without applying mutations. It is not a simulation of every side effect. The UI distinguishes known changes, predicted changes, uncertain changes and operations requiring user input.

### Plan approval

Approval is bound to the exact plan content. If the target disk, selected profile, target root or operation list changes, the plan must be regenerated and approved again.

Destructive storage operations require a separate confirmation screen naming the device and summarizing every partition and format action.

---

## 9. Execution engine

The executor runs typed operations in dependency order. Each operation has:
- stable operation ID
- operation type
- target context
- input parameters
- declared risk
- required privileges
- preconditions
- execution result
- verification result
- retry/resume policy

Illustrative lifecycle:

~~~text
Pending
  |
Precondition check
  |
Running
  |
Execute
  |
Verify
  +----> Completed
  +----> Failed
  +----> RequiresReboot
  +----> NeedsUserAction
  +----> Skipped
~~~

### Initial operation types

- InstallPackages
- RemovePackages (disabled or heavily guarded initially)
- DeployFiles
- BackupFiles
- EnableService
- DisableService
- SetSystemConfiguration
- GenerateInitramfs
- InstallBootloader
- PartitionDisk
- FormatFilesystem
- MountFilesystem
- InstallBaseSystem
- ConfigureTargetSystem
- VerifyPackage
- VerifyFile
- VerifyService

Operations should be small and composable. Avoid a single opaque "install desktop" operation.

### Idempotency

Each operation inspects current state before mutation:
- Do not reinstall an already installed package unless an explicit upgrade is requested.
- Do not duplicate service enablement.
- Compare managed file content or checksum before replacing it.
- Do not recreate an already correct directory or symlink.

Idempotency is operation-specific and must be tested.

### Retries and resume

Retry policies are explicit. Network downloads may be retryable; disk formatting must never be automatically retried after an ambiguous failure.

On resume, Forge re-inspects current state and reconciles it with persisted results. A recorded completed status is not sufficient if underlying state may have changed.

### Rollback

Universal rollback is not promised. Restoring a backed-up configuration may be reversible; partitioning or formatting is not. The planner classifies reversibility and provides recovery guidance. Prefer backups and checkpoints over claiming every action can be undone.

---

## 10. System and hardware detection

Detection is advisory and read-only. It should collect only information needed for planning:
- architecture, distribution and kernel
- UEFI/BIOS mode
- CPU vendor/model and relevant capabilities
- GPU vendor/device and driver state
- RAM
- block devices, partitions and filesystems
- network interfaces and connectivity
- installed package and service state
- display/session information in Setup mode

Hardware findings may influence recommendations and package selection, but never authorize destructive actions. Detection returns structured facts with confidence/availability markers. Missing information is unknown, not guessed.

---

## 11. Files and dotfiles management

### Path model

- Component sources are repository-relative.
- Destinations are relative to a declared root, such as user home or target system root.
- User identity and home directory are resolved at runtime.
- Path normalization and containment checks prevent escaping the intended root through parent traversal or symlinks.

### Deployment strategies

Initial strategies:
- **copy:** copy files into the target.
- **backup-and-copy:** back up existing content before replacing it.
- **symlink:** link a managed destination to a repository-managed source.
- **merge:** only for explicitly supported formats with defined semantics; not a generic recursive merge.

For personal dotfiles, symlinks may be convenient when a stable repository checkout is available. For system files and isolated component configuration, backup-and-copy is generally safer.

### Backups

Backups should preserve original paths and metadata where practical, use run-specific directories, never silently overwrite an earlier backup, and record source, destination, timestamp and operation ID.

### Secrets

Passwords, API tokens, private keys, Wi-Fi credentials and other secrets must not be stored in public profiles or committed dotfiles. A future design may support references to user-provided secret sources, but Forge must not silently export secrets.

---

## 12. Package and service management

### Pacman

Pacman is the supported package manager for the initial implementation. Forge should:
- check repository availability and package names
- install explicit package lists
- capture command output and exit status
- verify installation after changes
- avoid concurrent pacman processes
- respect pacman's database lock
- avoid package transactions while another package manager is active

Forge should not silently run a full system upgrade unless the user explicitly selects that action and reviews its consequences.

### AUR

AUR support is outside the initial trusted execution path. It requires a separate design for build isolation, source review, package provenance, privilege boundaries and user approval. AUR packages must not be treated as equivalent to signed official repository packages.

### systemd services

Service declarations express desired state (enabled, disabled, started or stopped). Forge distinguishes enabling a service at boot from starting it immediately. Changes are verified and reported.

---

## 13. Privilege and security model

Forge is a system administration tool and treats input definitions and downloaded content as potentially untrusted.

### Least privilege

- Read-only inspection runs as the invoking user wherever possible.
- TUI and CLI do not require running the entire process as root.
- Privileged operations use a narrow helper or explicitly elevated operation boundary.
- The privilege mechanism must be selected and documented before implementation; do not casually mix sudo, direct root execution and polkit.

### Input trust

- Validate TOML against a versioned schema.
- Reject unknown or unsupported operation types.
- Do not execute arbitrary command strings from manifests.
- Treat remote profiles as untrusted until origin and integrity are verified.
- Pin or verify downloaded assets where possible.
- Avoid shell interpolation; pass process arguments as structured argument arrays.

### Disk safety

- Enumerate disks and show model, size, path and existing partition layout.
- Require explicit selection of the target device.
- Re-check device identity immediately before destructive operations.
- Display exact partition, format and mount actions.
- Require a separate explicit confirmation for destructive operations.
- Never infer the target disk from "first disk", device ordering or profile name.
- Never format a disk in Setup mode.
- Abort if the selected device changes or cannot be identified confidently.

### Filesystem safety

Canonicalize paths where possible, enforce target-root containment, detect symlink traversal and path collisions, avoid following unexpected symlinks during deployment, use atomic writes where practical and preserve backups before destructive replacement.

### Logging and privacy

Logs must not include passwords, tokens, private key contents or secret environment variables. Usernames, hostnames, hardware identifiers and paths may be personal data; document what is logged and provide sensible retention controls.

---

## 14. State, logs and reports

Suggested Setup state location:

~~~text
/var/lib/synclite-forge/
├── state/
│   ├── current-run.json
│   └── runs/
├── backups/
└── logs/
~~~

A user-level cache may live under XDG directories. The exact split between system and user state should be finalized with the privilege model.

Full Install must persist state somewhere that survives the relevant workflow, such as the target root or a dedicated temporary location. The Live filesystem alone is not reliable persistence.

A run record should include:
- Forge version
- run ID and timestamps
- mode and target root
- profile and component IDs
- plan fingerprint
- operation statuses and results
- warnings, failures and reboot requirements
- backup references
- verification summary

Logs should be structured (tracing) and human-readable. Reports must be exportable without secrets.

---

## 15. TUI and CLI

### TUI screens

1. Welcome / mode selection
2. System overview
3. Profile selection
4. Component selection
5. Installation preset and disk selection (Full Install only)
6. User and locale settings
7. Plan review
8. Destructive operation confirmation
9. Execution progress and live logs
10. Failure recovery / resume
11. Final summary and diagnostics

Keyboard navigation should be consistent. Important operations must not rely on color alone; use text labels and clear status indicators.

### Proposed CLI

~~~text
forge
forge inspect
forge profile list
forge component list
forge validate <profile>
forge plan --profile <id>
forge apply --plan <plan-id>
forge verify
forge report --run <run-id>
forge resume <run-id>
~~~

Exact syntax is provisional. Non-interactive commands must fail safely when required decisions are missing.

---

## 16. Testing strategy

Testing begins before disk installation is implemented.

### Unit tests

- TOML parsing and schema validation
- profile/component ID validation
- dependency ordering and cycle detection
- conflict detection
- deterministic plan generation
- path containment and symlink handling
- operation state transitions
- resume reconciliation
- sensitive-field redaction in logs

### Integration tests

Use fake providers and temporary directory roots to test package command construction, file backup/deployment, service state handling, plan approval invalidation, operation failure/recovery and idempotent re-runs.

### Virtual machine tests

Use QEMU with disposable virtual disks and UEFI firmware for Full Install. Test:
- successful clean install
- invalid disk selection
- user cancellation before formatting
- interrupted package installation
- interrupted configuration deployment
- reboot-required workflow
- missing network
- insufficient storage
- target-root vs Live-root isolation

Never use a real personal disk as the first test target. Do not test destructive workflows on the developer's daily-use machine.

### Release gates

A release that can modify disks must pass a documented VM test matrix. A Setup-only release must be tested against a disposable Arch installation and an unsupported environment to confirm safe refusal.

---

## 17. Live ISO and Arch integration

Archiso is the planned base for the bootable Forge environment. The ISO should include only tools needed for boot, hardware inspection, networking, storage inspection, supported filesystem operations, base installation, Forge UI and diagnostics.

Use established Arch tools rather than reimplementing them:
- pacstrap for installing the base system
- genfstab for generating filesystem table entries
- arch-chroot for target-system configuration
- pacman for package transactions

Exact command invocation and target-root handling must be encapsulated in tested providers. The ISO build process should be reproducible and documented.

---

## 18. Roadmap and exit criteria

### Phase 1 — Foundation
- Initialize Rust workspace and CI.
- Define domain models and error types.
- Implement CLI skeleton.
- Load and validate TOML profiles/components.
- Add example minimal profile and fixtures.

**Exit:** definitions load deterministically; invalid definitions produce useful errors; no system mutation occurs.

### Phase 2 — Setup engine
- Implement read-only Arch detection.
- Implement pacman inspection and installation provider.
- Implement safe file deployment and backups.
- Implement systemd service provider.
- Add verification and structured logs.

**Exit:** a disposable Arch VM can receive a small profile; a second run produces no unnecessary changes.

### Phase 3 — Planning and state
- Implement dependency graph and conflict detection.
- Generate stable plans and dry-run output.
- Add plan approval/fingerprint.
- Persist run state and support safe resume.

**Exit:** plans are deterministic; changed inputs invalidate approval; interrupted safe operations can be reconciled.

### Phase 4 — TUI
- Build navigation and screens.
- Show profile/component details and dependencies.
- Show plan diff and risk levels.
- Display progress, logs and failure recovery.

**Exit:** Setup workflows can be completed through TUI without bypassing core safety checks.

### Phase 5 — Full Installer
- Build Archiso image.
- Add storage discovery and reviewed installation presets.
- Implement explicit disk plan and confirmation.
- Implement partition, format and mount providers.
- Install base Arch and configure target root.
- Apply the same profile/component engine.

**Exit:** clean install succeeds in disposable QEMU/UEFI environments and destructive actions are correctly gated.

### Phase 6 — Reliability
- Expand VM matrix.
- Test failure injection and resume.
- Improve backup/restore and diagnostic reports.
- Review privilege and secret handling.
- Document supported hardware and limitations.

### Phase 7 — 1.0
- Freeze initial schemas and CLI.
- Publish installation and recovery documentation.
- Ship Synclite Laptop profile.
- Establish release and compatibility policy.

---

## 19. Deferred decisions

The binding decision register is [DECISIONS.md](DECISIONS.md). This section is a technical summary; update both documents when a deferred item is resolved. Resolve these before implementing the relevant phase; do not silently decide them through defaults.

1. Exact privilege boundary: sudo subprocess, dedicated helper or polkit.
2. Exact supported filesystem and bootloader combinations for the initial x86_64 + UEFI target.
3. Initial filesystem and bootloader combinations.
4. Whether Btrfs subvolume layouts are included in the first storage preset.
5. Whether configuration sources are bundled in the ISO, downloaded at runtime or selected by the user.
6. How profile and component versions are pinned and updated.
7. Whether user-level and system-level components share one manifest schema.
8. Exact state directory and backup retention policy.
9. Whether Setup may perform package upgrades, and how they are presented.
10. License and contribution policy.

---

## 20. First implementation milestone

The workspace bootstrap now exists. This does not mean the milestone below is complete: inspection, TOML validation, planning, file deployment and verification remain unimplemented.

The first useful milestone is not a full OS installer. It is a safe Setup prototype.

Acceptance criteria:
- launch through a CLI;
- inspect an Arch system without modifying it;
- parse and validate a TOML profile;
- resolve a small component dependency graph;
- generate a readable dry-run plan;
- deploy a test configuration into a temporary root with backup behavior;
- verify resulting files;
- record a structured run report;
- run twice without unnecessary duplicate changes.

Only after these criteria are met should privileged system operations and then Full Install be introduced.

---

## Appendix A — Terminology

| Term | Meaning |
|---|---|
| Profile | Selection of components and options describing a desired environment |
| Component | Reusable unit of packages, files, services and verification |
| Preset | Base OS or storage installation configuration |
| Desired state | Target configuration requested by the user |
| Observed state | Current detected system state |
| Plan | Ordered operations required to reach desired state |
| Operation | Typed, auditable unit of work |
| Provider | Adapter that performs a class of system operation |
| Run | One execution attempt with persistent status and logs |
| Target root | Filesystem root of the OS being installed or configured |
| Live environment | Temporary booted Forge system used for Full Install |

## Appendix B — Reference tooling

- Archiso: https://wiki.archlinux.org/title/Archiso
- Arch installation guide: https://wiki.archlinux.org/title/Installation_guide
- Ratatui: https://ratatui.rs/
- Crossterm: https://docs.rs/crossterm/
- Serde: https://serde.rs/
- TOML: https://toml.io/
- QEMU: https://www.qemu.org/docs/master/
