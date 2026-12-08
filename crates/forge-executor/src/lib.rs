//! Executes approved, typed plans and records operation outcomes.
//!
//! The initial implementation provides guarded lifecycle state and an
//! in-memory report store. It deliberately does not dispatch mutating system
//! operations until the D-011 privilege boundary and provider contracts are
//! accepted.

pub mod error;
pub mod operation;
pub mod runner;
pub mod state;

pub use error::ExecutionError;
pub use operation::{ExecutionEvent, ExecutionEventKind};
pub use runner::ExecutionRunner;
pub use state::{ExecutionSession, InMemoryRunStore, RunStore};
