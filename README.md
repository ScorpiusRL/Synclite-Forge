# Synclite Forge

> **Build your system. Shape your environment.**

Synclite Forge is a modular installer and configuration manager for **Arch Linux**. It aims to turn a clean installation into a reproducible, maintainable environment using declarative profiles and reusable components.

## Project status

**Foundation in progress.** The Rust workspace, crate boundaries, architecture decision register, the canonical domain model and the declarative definition loader are present. Versioned TOML profiles, components and presets load into a validated registry. A first read-only system-inspection layer is implemented for OS metadata, pacman package state, managed-file metadata and live-host systemd status. The initial `forge-core` Setup planner resolves component dependencies, detects conflicts and compares package/service state to generate a deterministic, dependency-ordered, fingerprinted plan. The `forge` CLI now exposes this foundation through read-only `validate`, `inspect` and `plan` commands. `forge-executor` has a non-mutating lifecycle scaffold for approved plans, dependency-guarded transitions, verification-gated success, structured events and an in-memory report store. It does not yet invoke system providers or mutate the machine. File deployment, interactive approval orchestration, concrete execution, TUI screens and installation workflows remain unimplemented.

## Command-line interface (read-only)

```bash
cargo run -p forge-cli -- validate --definitions profiles/
cargo run -p forge-cli -- inspect --target-root / --package git --service sshd.service
cargo run -p forge-cli -- plan --definitions . --target-root / --profile workstation
```

- `validate` loads the whole definitions tree; an invalid or partial tree fails instead of returning a partial registry.
- `inspect` reads OS metadata, selected pacman records and systemd units from an explicit target root. Unknown observations stay unknown.
- `plan` prints the selected profiles and components, operations with dependencies, risk and privilege, warnings, assumptions and the canonical fingerprint, then states that nothing was applied.

All three commands are read-only. They never partition, format, install packages, enable services or create an approval. Exit code `0` is success, `1` is an application/inspection failure and `2` is a usage error. A target root and at least one profile must always be given explicitly.

## Two operating modes

- **Full Install:** boot a Forge Live USB, prepare a target disk, install base Arch Linux, configure the target system and apply a selected profile.
- **Setup:** inspect and configure an already installed Arch Linux system without reinstalling it.

Both modes use one shared Rust core and the same component definitions. The first interactive interface is a terminal UI (TUI). A CLI is included as the development, diagnostic and automation entry point.

## Goals

- Reproducible installation and configuration of Arch Linux.
- Modular components and reusable system profiles.
- Hardware and current-state detection.
- Dependency resolution and conflict detection.
- A reviewable plan before applying changes.
- Safe handling of disks, files, services and privileges.
- Structured logs, persistent run state and verification.
- Incremental component installation and configuration updates.
- Testability in disposable environments and QEMU virtual machines.

## Architecture

~~~text
                         Synclite Forge
                               |
                    +----------+----------+
                    |                     |
                 Full Install            Setup
                    |                     |
              Archiso Live          Existing Arch Linux
                    |                     |
                    +----------+----------+
                               |
                         Shared Core
                               |
       +-----------+-----------+-----------+-----------+
       |           |           |           |           |
    Detection   Profiles   Planning    Execution   Verification
                   |
             Components
                   |
        Packages / Files / Services
~~~

The core owns planning and orchestration. System-specific operations are isolated behind providers and typed operations. The TUI collects choices and displays progress; it does not perform privileged changes itself.

Read the project documents in this order: [Architecture](docs/ARCHITECTURE.md), [Accepted decisions](docs/DECISIONS.md), [Rust workspace guide](docs/WORKSPACE.md), and [Crate interface contract](docs/INTERFACES.md). The decision register is binding; unresolved topics are explicitly listed there.

## Planned technology

| Area | Technology |
|---|---|
| Main language | Rust |
| System integration | Bash, only for small and auditable Arch-tooling integrations |
| TUI | Ratatui + Crossterm |
| CLI | Clap |
| Configuration | TOML + Serde |
| Errors | thiserror + anyhow |
| Logging | tracing |
| Live environment | Archiso |
| Base installation | pacstrap, genfstab, arch-chroot |
| Package manager | pacman |
| Testing | Rust tests, temporary roots, QEMU/UEFI VMs |

AUR support is not part of the initial trusted execution path; it requires a separate security and build-isolation design.

## Repository layout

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
    └── ARCHITECTURE.md
~~~

The Rust workspace and crate skeleton exist. `profiles/`, `components/` and `presets/` hold minimal schema-version-1 examples that the loader tests load. ISO assets and integration tests for installation workflows will be added in later milestones.

## Planned workflow

### Setup

1. Inspect the current system.
2. Select a profile or individual components.
3. Resolve dependencies and detect conflicts.
4. Generate a plan and review all proposed changes.
5. Approve privileged operations.
6. Apply changes, show progress and record logs.
7. Verify the result and save a report.

### Full Install

1. Boot the Forge Live USB.
2. Inspect hardware and available disks.
3. Select a storage preset and target disk.
4. Review the exact partition and formatting actions.
5. Explicitly confirm destructive operations.
6. Install base Arch Linux and configure the target root.
7. Apply the same profile/component engine used by Setup.
8. Verify the installation and present a summary.

## Safety principles

- Never format or repartition a disk based only on profile selection.
- Show the exact target device and data-loss consequences before destructive operations.
- Require a separate confirmation for disk changes.
- Keep the Live root distinct from the installed target root.
- Use least privilege; do not run the entire application as root without need.
- Back up managed files before replacing them.
- Validate paths and prevent writes outside intended roots.
- Keep secrets out of profiles, repositories and logs.
- Do not execute arbitrary shell commands embedded in TOML.
- Verify operations rather than trusting exit codes alone.
- Prefer checkpoints and safe continuation; do not promise universal rollback.

## Profiles and components

Profiles describe a desired software environment. Components are reusable units such as Hyprland, Quickshell, Fish, Kitty, SwayNC, fonts, themes, development tools and services.

Storage presets are separate from software profiles. The same component definitions should work in Full Install and Setup. Component manifests are declarative TOML with a strictly validated schema version and reject unknown fields; they cannot embed shell execution.

## Roadmap

| Phase | Focus |
|---|---|
| 1. Foundation | Rust workspace, CLI, TOML loading and core models |
| 2. Setup engine | Inspect and configure an existing Arch installation |
| 3. Planning | Dependencies, conflicts, dry-run plans and state tracking |
| 4. TUI | Selection, review, progress and diagnostics |
| 5. Full installer | Archiso, storage workflow and base Arch installation |
| 6. Reliability | Resume, backups, verification and VM testing |
| 7. 1.0 | Stable release, documentation and Synclite Laptop profile |

The first implementation milestone should be a safe, non-destructive Setup prototype. Full Install must be tested against disposable QEMU virtual disks before it is used on real hardware.

## License

**To be decided.** Until a license is added, no permission to reuse, modify or redistribute this project should be assumed.
