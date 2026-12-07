//! Loading, validating, and indexing declarative profile/component definitions.
//!
//! Parsing definitions must never execute commands or mutate the host system.

pub mod loader;
pub mod registry;
pub mod schema;
