//! Stable domain types and rules shared by all Forge layers.
//!
//! This crate intentionally has no dependency on terminal UI, TOML,
//! serialization formats, command execution, or concrete operating-system APIs.

pub mod error;
pub mod model;

pub use error::DomainError;
pub use model::*;
