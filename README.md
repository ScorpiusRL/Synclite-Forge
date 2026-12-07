# Synclite Forge

> **Build your system. Shape your environment.**

Synclite Forge is a modular installer and configuration manager for **Arch Linux**. It aims to turn a clean installation into a reproducible, maintainable environment using declarative profiles and reusable components.

## Project status

**Planning / architecture stage.** This repository is being established before implementation. The features below are design goals, not claims about existing functionality.

## Two operating modes

- **Full Install:** boot a Forge Live USB, prepare a target disk, install base Arch Linux, configure the target system and apply a selected profile.
- **Setup:** inspect and configure an already installed Arch Linux system without reinstalling it.

Both modes use one shared Rust core and the same component definitions. The first interface is a terminal UI (TUI), with a CLI planned for automation and advanced use.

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

See **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** for the detailed architecture, data model, component format, execution lifecycle, security model, testing strategy and roadmap.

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

## Planned repository layout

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

This is a target layout, not a claim that these files and crates already exist.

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

Storage presets are separate from software profiles. The same component definitions should work in Full Install and Setup. Component manifests will be declarative TOML and will not permit arbitrary embedded shell execution in the initial design.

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
