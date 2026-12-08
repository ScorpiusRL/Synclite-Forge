//! Read-only inspection and narrow adapters for supported system facilities.
//! Manifest data never becomes a shell command, executable path, or process
//! environment. Mutating providers remain unavailable until the D-011
//! privilege boundary and operation safety contracts are implemented.
pub mod detection;
pub mod error;
pub mod providers;
pub mod target;

pub use detection::{ArchSystemInspector, InspectionScope, SystemInspector};
pub use error::SystemError;
pub use providers::{
    ArchPackageDbProvider, FileObservation, FileProvider, LocalFileProvider,
    PackageProvider, ServiceProvider, SystemProviders, SystemdServiceProvider,
};
pub use target::{ResolvedTarget, TargetArea};
