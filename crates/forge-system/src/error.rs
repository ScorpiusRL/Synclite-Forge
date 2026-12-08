//! Structured errors for safe system inspection and provider operations.
use std::{io, path::PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum SystemError {
    #[error("failed to {operation} {path:?}: {source}")]
    Io {
        operation: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("invalid target root {path:?}: {reason}")]
    InvalidTarget { path: PathBuf, reason: String },
    #[error("managed path {path:?} escapes target root {root:?}")]
    PathEscape { path: PathBuf, root: PathBuf },
    #[error("managed path contains an unresolved symlink that cannot be contained: {path:?}")]
    UnresolvedSymlink { path: PathBuf },
    #[error("managed path must be relative and contain no '.' or '..' components: {0:?}")]
    InvalidManagedPath(PathBuf),
    #[error("operation target {0} cannot be resolved as a filesystem root")]
    UnsupportedTarget(&'static str),
    #[error("invalid {field} in {path:?}: {reason}")]
    InvalidData { path: PathBuf, field: &'static str, reason: String },
    #[error("required system facility is unavailable: {0}")]
    Unavailable(&'static str),
    #[error("system command {program:?} failed with status {status:?}")]
    CommandFailed { program: &'static str, status: Option<i32> },
}
impl SystemError {
    pub(crate) fn io(operation: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io { operation, path: path.into(), source }
    }
}
