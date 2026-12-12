//! Read-only system inspection as an application use case.
//!
//! Inspection is deliberately separate from definition loading and planning:
//! `forge inspect` must work without a definitions tree. Frontends still depend
//! only on `forge-core`; provider handles and inspection scopes stay inside
//! this module.

use forge_domain::{PackageName, ServiceName, SystemSnapshot, TargetContext};
use forge_system::{ArchSystemInspector, InspectionScope, SystemInspector};

use crate::ApplicationError;

/// Which packages an inspection should observe.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PackageSelection {
    /// Do not query packages.
    #[default]
    None,
    /// Query every installed package.
    All,
    /// Query the named packages.
    Named(Vec<PackageName>),
}

/// Explicit, read-only inspection request.
///
/// Only requested data is queried. Unknown values stay unknown; the
/// application never turns a missing observation into a negative fact.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InspectionRequest {
    /// Whether to read operating-system metadata.
    pub operating_system: bool,
    /// Package observations to request.
    pub packages: PackageSelection,
    /// Systemd units to observe.
    pub services: Vec<ServiceName>,
}

impl InspectionRequest {
    /// Request operating-system metadata only.
    pub fn operating_system() -> Self {
        Self { operating_system: true, ..Self::default() }
    }

    fn scope(&self) -> InspectionScope {
        let packages = match &self.packages {
            PackageSelection::None => Some(Vec::new()),
            PackageSelection::All => None,
            PackageSelection::Named(names) => Some(names.clone()),
        };
        InspectionScope {
            operating_system: self.operating_system,
            packages,
            services: self.services.clone(),
        }
    }
}

/// Application service for read-only system inspection.
///
/// The inspector is injected so tests can use a fake and the CLI can use the
/// local Arch inspector without depending on `forge-system` directly.
pub struct SystemApplication<I> {
    inspector: I,
}

impl<I> SystemApplication<I>
where
    I: SystemInspector,
{
    pub fn new(inspector: I) -> Self {
        Self { inspector }
    }

    /// Inspect the requested parts of the system at `target`.
    pub fn inspect(
        &self,
        target: &TargetContext,
        request: &InspectionRequest,
    ) -> Result<SystemSnapshot, ApplicationError> {
        self.inspector.inspect(target, &request.scope()).map_err(ApplicationError::from)
    }
}

impl SystemApplication<ArchSystemInspector> {
    /// Build the application service backed by the local Arch inspector.
    pub fn local() -> Self {
        Self::new(ArchSystemInspector::default())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Mutex;

    use forge_domain::{
        OperatingSystemInfo, PackageObservation, ServiceObservation, TargetContext,
    };
    use forge_system::{InspectionScope, SystemError};

    use super::*;

    struct FakeInspector {
        snapshot: SystemSnapshot,
        scopes: Mutex<Vec<InspectionScope>>,
    }

    impl FakeInspector {
        fn new(snapshot: SystemSnapshot) -> Self {
            Self { snapshot, scopes: Mutex::new(Vec::new()) }
        }

        fn recorded_scopes(&self) -> Vec<InspectionScope> {
            self.scopes.lock().expect("scope mutex").clone()
        }
    }

    impl SystemInspector for FakeInspector {
        fn inspect(
            &self,
            _target: &TargetContext,
            scope: &InspectionScope,
        ) -> Result<SystemSnapshot, SystemError> {
            self.scopes.lock().expect("scope mutex").push(scope.clone());
            Ok(self.snapshot.clone())
        }
    }

    struct FailingInspector;

    impl SystemInspector for FailingInspector {
        fn inspect(
            &self,
            _target: &TargetContext,
            _scope: &InspectionScope,
        ) -> Result<SystemSnapshot, SystemError> {
            Err(SystemError::Unavailable("test inspection"))
        }
    }

    fn target() -> TargetContext {
        TargetContext::setup("/tmp/forge-inspection-test", None).expect("target context")
    }

    fn package(name: &str) -> PackageName {
        PackageName::new(name).expect("package name")
    }

    fn service(name: &str) -> ServiceName {
        ServiceName::new(name).expect("service name")
    }

    #[test]
    fn operating_system_request_queries_only_metadata() {
        let inspector = FakeInspector::new(SystemSnapshot {
            os: Some(OperatingSystemInfo {
                id: Some("arch".into()),
                version: Some("rolling".into()),
                architecture: None,
            }),
            packages: vec![],
            services: vec![],
        });
        let application = SystemApplication::new(inspector);
        let request = InspectionRequest::operating_system();

        let snapshot = application.inspect(&target(), &request).expect("inspection");
        assert_eq!(snapshot.os.as_ref().and_then(|os| os.id.as_deref()), Some("arch"));

        let scopes = application.inspector.recorded_scopes();
        assert_eq!(scopes.len(), 1);
        assert!(scopes[0].operating_system);
        assert_eq!(scopes[0].packages, Some(Vec::new()));
        assert!(scopes[0].services.is_empty());
    }

    #[test]
    fn package_selection_maps_to_the_provider_scope() {
        let inspector = FakeInspector::new(SystemSnapshot::default());
        let application = SystemApplication::new(inspector);
        let target = target();

        application
            .inspect(
                &target,
                &InspectionRequest {
                    operating_system: false,
                    packages: PackageSelection::All,
                    services: vec![],
                },
            )
            .expect("all packages");
        application
            .inspect(
                &target,
                &InspectionRequest {
                    operating_system: false,
                    packages: PackageSelection::Named(vec![package("git"), package("vim")]),
                    services: vec![service("sshd.service")],
                },
            )
            .expect("named packages");
        application
            .inspect(
                &target,
                &InspectionRequest {
                    operating_system: false,
                    packages: PackageSelection::None,
                    services: vec![],
                },
            )
            .expect("no packages");

        let scopes = application.inspector.recorded_scopes();
        assert_eq!(scopes.len(), 3);
        assert_eq!(scopes[0].packages, None);
        assert_eq!(scopes[1].packages, Some(vec![package("git"), package("vim")]));
        assert_eq!(scopes[1].services, vec![service("sshd.service")]);
        assert_eq!(scopes[2].packages, Some(Vec::new()));
    }

    #[test]
    fn inspection_returns_observations_without_interpreting_unknown_values() {
        let inspector = FakeInspector::new(SystemSnapshot {
            os: None,
            packages: vec![PackageObservation {
                name: package("git"),
                installed: false,
                version: None,
            }],
            services: vec![ServiceObservation {
                name: service("sshd.service"),
                enabled: None,
                active: None,
            }],
        });
        let application = SystemApplication::new(inspector);
        let snapshot = application
            .inspect(&target(), &InspectionRequest::operating_system())
            .expect("inspection");

        assert!(snapshot.os.is_none());
        assert!(!snapshot.packages[0].installed);
        assert_eq!(snapshot.services[0].enabled, None);
        assert_eq!(snapshot.services[0].active, None);
    }

    #[test]
    fn inspection_failures_are_application_errors() {
        let application = SystemApplication::new(FailingInspector);
        let error = application
            .inspect(&target(), &InspectionRequest::operating_system())
            .expect_err("inspection must fail");
        assert!(matches!(
            error,
            ApplicationError::System(SystemError::Unavailable("test inspection"))
        ));
    }
}
