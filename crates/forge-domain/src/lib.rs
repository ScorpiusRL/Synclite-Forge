//! Stable domain types and rules shared by all Forge layers.
//!
//! This crate must remain independent from terminal UI, command execution,
//! operating-system providers, and concrete infrastructure libraries.

/// Domain model namespace. Types will be introduced here as their invariants
/// are designed and covered by tests.
pub mod model;

/// Domain-level errors and validation failures.
pub mod error;
