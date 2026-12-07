# Rust Workspace Guide

**Status:** Initial implementation baseline

This document maps the system architecture to the actual Rust workspace. The detailed public contracts, data flow, error ownership and implementation order are specified in [INTERFACES.md](INTERFACES.md).

## Crate responsibilities

| Crate | Owns | Must not own |
|---|---|---|
| `forge-domain` | Domain types, invariants, validation errors | I/O, UI, process execution, concrete OS APIs |
| `forge-components` | TOML parsing, schema validation, profile/component registry | Applying changes or executing manifest commands |
| `forge-system` | Read-only detection and provider adapters for OS facilities | User workflows, TUI, arbitrary manifest-driven commands |
| `forge-executor` | Typed operations, execution lifecycle, checkpoints and results | Parsing untrusted TOML or deciding user intent |
| `forge-core` | Application use cases, planning, orchestration and approval | Terminal rendering and direct UI interaction |
| `forge-cli` | CLI argument parsing and textual output | Business rules and privileged implementation |
| `forge-tui` | Ratatui screens and interaction state | System mutation and direct privileged commands |

## Dependency direction

```text
forge-cli ─────┐
               ├──> forge-core ──> forge-domain
forge-tui ─────┘        │
                        ├──> forge-components ──> forge-domain
                        ├──> forge-executor ─────> forge-domain + forge-system
                        └──> forge-system ───────> forge-domain
```

Rules:

1. `forge-domain` is the innermost crate and must not depend on other workspace crates.
2. Frontends call application use cases; they do not reimplement them.
3. Component loading produces validated definitions and has no execution side effects.
4. The executor accepts an approved, typed plan, not raw manifest text.
5. System access is isolated behind explicit provider interfaces and target contexts.
6. Dependencies must not form cycles. Move shared abstractions inward rather than adding reverse dependencies.
7. Split crates only when doing so creates a real boundary, test seam, or independent responsibility.

## Initial executable behavior

The `forge` binary is deliberately non-destructive. It only displays help/bootstrap information and clearly reports that inspection and validation are not implemented. Placeholder commands must never imply that work was performed.

## Development commands

```bash
cargo fmt --all -- --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

These are the intended local quality gates. CI will adopt them when the workflow is added.
