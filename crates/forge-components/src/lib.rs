//! Loading, validating, and indexing declarative profile/component definitions.
//!
//! This crate turns versioned TOML documents into validated `forge-domain`
//! values. It performs no I/O beyond reading its definition tree, executes
//! nothing declared in a document, and never inspects or mutates the host.
//!
//! The public surface is the immutable [`DefinitionRegistry`] plus the
//! [`DefinitionError`] taxonomy. TOML document structs stay private so other
//! crates depend on canonical domain values rather than on a serialization
//! format.

pub mod error;
mod loader;
mod registry;
mod schema;

pub use error::{DefinitionError, DefinitionKind, ReferenceKind};
pub use registry::DefinitionRegistry;
pub use schema::SUPPORTED_SCHEMA_VERSION;
