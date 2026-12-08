use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use forge_domain::{
    PackageName, PackageObservation, ServiceName, ServiceObservation, TargetContext,
};
use forge_system::{
    ArchPackageDbProvider, ArchSystemInspector, FileObservation, FileProvider, InspectionScope,
    LocalFileProvider, PackageProvider, ResolvedTarget, ServiceProvider, SystemError,
    SystemInspector, SystemProviders, SystemdServiceProvider,
};

#[allow(clippy::expect_used)]
fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir()
        .join(format!("synclite-forge-system-integration-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create fixture root");
    path
}

#[test]
#[allow(clippy::expect_used)]
fn reads_installed_packages_from_pacman_local_database() {
    let root = temp_root("pacman");
    let package_dir = root.join("var/lib/pacman/local/demo-package-1.2-1");
    fs::create_dir_all(&package_dir).expect("create pacman fixture");
    fs::write(package_dir.join("desc"), "%NAME%\ndemo-package\n\n%VERSION%\n1.2-1\n")
        .expect("write package metadata");

    let target = ResolvedTarget::new(&root).expect("resolve target");
    let provider = ArchPackageDbProvider;
    let installed = provider.installed(&target, None).expect("read package db");
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].name.as_str(), "demo-package");
    assert_eq!(installed[0].version.as_deref(), Some("1.2-1"));

    let requested = vec![
        PackageName::new("demo-package").expect("valid package"),
        PackageName::new("missing-package").expect("valid package"),
    ];
    let observed = provider.installed(&target, Some(&requested)).expect("query packages");
    assert_eq!(observed.len(), 2);
    assert!(observed[0].installed);
    assert!(!observed[1].installed);
    assert_eq!(observed[1].version, None);
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn missing_pacman_database_is_an_error_not_an_empty_result() {
    let root = temp_root("pacman-missing");
    let target = ResolvedTarget::new(&root).expect("resolve target");
    let error = ArchPackageDbProvider
        .installed(&target, None)
        .expect_err("missing database must be reported");
    assert!(matches!(error, SystemError::Io { operation: "read pacman local database", .. }));
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn missing_package_metadata_is_an_error() {
    let root = temp_root("pacman-no-desc");
    fs::create_dir_all(root.join("var/lib/pacman/local/broken-1-1"))
        .expect("create broken package directory");
    let target = ResolvedTarget::new(&root).expect("resolve target");
    let error = ArchPackageDbProvider
        .installed(&target, None)
        .expect_err("missing metadata must be reported");
    assert!(matches!(error, SystemError::Io { operation: "read pacman package metadata", .. }));
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn inspector_reads_os_metadata_from_explicit_target_root() {
    let root = temp_root("os-release");
    fs::create_dir_all(root.join("etc")).expect("create etc");
    fs::write(root.join("etc/os-release"), "ID=arch\nVERSION_ID=rolling\n")
        .expect("write os-release");
    let target = TargetContext::setup(root.clone(), None).expect("target context");
    let inspector = ArchSystemInspector::default();

    let snapshot =
        inspector.inspect(&target, &InspectionScope::operating_system()).expect("inspect target");
    let os = snapshot.os.expect("OS metadata");
    assert_eq!(os.id.as_deref(), Some("arch"));
    assert_eq!(os.version.as_deref(), Some("rolling"));
    assert!(snapshot.packages.is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn falls_back_to_usr_lib_os_release() {
    let root = temp_root("os-release-fallback");
    fs::create_dir_all(root.join("usr/lib")).expect("create usr/lib");
    fs::write(root.join("usr/lib/os-release"), "ID=arch\nVERSION_ID=2026.01\n")
        .expect("write os-release");
    let target = TargetContext::setup(root.clone(), None).expect("target context");

    let snapshot = ArchSystemInspector::default()
        .inspect(&target, &InspectionScope::operating_system())
        .expect("inspect target");
    let os = snapshot.os.expect("OS metadata");
    assert_eq!(os.id.as_deref(), Some("arch"));
    assert_eq!(os.version.as_deref(), Some("2026.01"));
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn missing_os_release_is_unknown() {
    let root = temp_root("os-release-missing");
    let target = TargetContext::setup(root.clone(), None).expect("target context");
    let snapshot = ArchSystemInspector::default()
        .inspect(&target, &InspectionScope::operating_system())
        .expect("inspect target");
    assert!(snapshot.os.is_none());
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn follows_in_root_os_release_symlink() {
    use std::os::unix::fs::symlink;
    let root = temp_root("os-release-link");
    fs::create_dir_all(root.join("etc")).expect("create etc");
    fs::create_dir_all(root.join("usr/lib")).expect("create usr/lib");
    fs::write(root.join("usr/lib/os-release"), "ID=arch\n").expect("write os-release");
    symlink("../usr/lib/os-release", root.join("etc/os-release")).expect("os-release symlink");
    let target = TargetContext::setup(root.clone(), None).expect("target context");

    let snapshot = ArchSystemInspector::default()
        .inspect(&target, &InspectionScope::operating_system())
        .expect("inspect target");
    assert_eq!(snapshot.os.expect("OS metadata").id.as_deref(), Some("arch"));
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn rejects_os_release_symlink_outside_target() {
    use std::os::unix::fs::symlink;
    let root = temp_root("os-release-escape");
    let outside = temp_root("os-release-outside");
    fs::create_dir_all(root.join("etc")).expect("create etc");
    fs::write(outside.join("os-release"), "ID=evil\n").expect("write outside os-release");
    symlink(outside.join("os-release"), root.join("etc/os-release")).expect("os-release symlink");
    let target = TargetContext::setup(root.clone(), None).expect("target context");

    let error = ArchSystemInspector::default()
        .inspect(&target, &InspectionScope::operating_system())
        .expect_err("escaping os-release must be rejected");
    assert!(matches!(error, SystemError::PathEscape { .. }));
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(outside);
}

#[test]
#[allow(clippy::expect_used)]
fn offline_service_state_is_unknown_not_false() {
    let root = temp_root("offline-service");
    let target = ResolvedTarget::new(&root).expect("resolve target");
    let service = ServiceName::new("example.service").expect("valid service");
    let observation =
        SystemdServiceProvider.inspect(&target, &service).expect("offline inspection");
    assert_eq!(observation.enabled, None);
    assert_eq!(observation.active, None);
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn offline_inspection_scope_never_invokes_the_live_host() {
    let root = temp_root("offline-scope");
    let target = TargetContext::setup(root.clone(), None).expect("target context");
    let scope =
        InspectionScope::services(vec![ServiceName::new("example.service").expect("service")]);
    let snapshot =
        ArchSystemInspector::default().inspect(&target, &scope).expect("inspect offline target");
    assert!(snapshot.os.is_none());
    assert!(snapshot.packages.is_empty());
    assert_eq!(snapshot.services.len(), 1);
    assert_eq!(snapshot.services[0].enabled, None);
    assert_eq!(snapshot.services[0].active, None);
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn local_file_provider_reports_metadata() {
    let root = temp_root("file-provider");
    fs::create_dir_all(root.join("etc")).expect("create etc");
    fs::write(root.join("etc/file"), "abc").expect("write file");
    fs::create_dir_all(root.join("var")).expect("create var");
    let target = ResolvedTarget::new(&root).expect("resolve target");
    let provider = LocalFileProvider;

    let file = provider.inspect(&target, Path::new("etc/file")).expect("inspect file");
    assert!(file.exists);
    assert!(file.is_file);
    assert!(!file.is_directory);
    assert!(!file.is_symlink);
    assert_eq!(file.size, Some(3));

    let directory = provider.inspect(&target, Path::new("var")).expect("inspect directory");
    assert!(directory.exists);
    assert!(directory.is_directory);
    assert!(!directory.is_file);
    assert_eq!(directory.size, None);

    let missing = provider.inspect(&target, Path::new("etc/missing")).expect("inspect missing");
    assert!(!missing.exists);
    assert!(!missing.is_file);
    assert!(!missing.is_directory);
    assert!(!missing.is_symlink);
    assert_eq!(missing.size, None);
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn local_file_provider_reports_in_root_symlink_without_following_it() {
    use std::os::unix::fs::symlink;
    let root = temp_root("file-provider-link");
    fs::create_dir_all(root.join("real")).expect("create real");
    fs::write(root.join("real/file"), "content").expect("write file");
    symlink("real/file", root.join("alias")).expect("symlink");
    let target = ResolvedTarget::new(&root).expect("resolve target");

    let observation = LocalFileProvider.inspect(&target, Path::new("alias")).expect("inspect link");
    assert!(observation.exists);
    assert!(observation.is_symlink);
    assert!(!observation.is_file);
    assert!(!observation.is_directory);
    assert_eq!(observation.size, None);
    let _ = fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn local_file_provider_rejects_escaping_symlink() {
    use std::os::unix::fs::symlink;
    let root = temp_root("file-provider-escape");
    let outside = temp_root("file-provider-outside");
    fs::write(outside.join("secret"), "no").expect("write outside fixture");
    symlink(outside.join("secret"), root.join("escape")).expect("symlink");
    let target = ResolvedTarget::new(&root).expect("resolve target");

    let error = LocalFileProvider
        .inspect(&target, Path::new("escape"))
        .expect_err("escaping symlink must be rejected");
    assert!(matches!(error, SystemError::PathEscape { .. }));
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(outside);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn rejects_pacman_metadata_symlink_outside_target() {
    use std::os::unix::fs::symlink;
    let root = temp_root("pacman-symlink");
    let outside = temp_root("pacman-outside");
    let package_dir = root.join("var/lib/pacman/local/evil-1-1");
    fs::create_dir_all(&package_dir).expect("create package directory");
    fs::write(outside.join("desc"), "%NAME%\nevil\n\n%VERSION%\n1-1\n")
        .expect("write outside metadata");
    symlink(outside.join("desc"), package_dir.join("desc")).expect("create metadata symlink");

    let target = ResolvedTarget::new(&root).expect("resolve target");
    let error = ArchPackageDbProvider
        .installed(&target, None)
        .expect_err("metadata symlink must be rejected");
    assert!(matches!(error, forge_system::SystemError::PathEscape { .. }));
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(outside);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn rejects_nested_pacman_metadata_symlink_outside_target() {
    use std::os::unix::fs::symlink;
    let root = temp_root("pacman-nested");
    let outside = temp_root("pacman-nested-outside");
    let package_dir = root.join("var/lib/pacman/local/evil-1-1");
    fs::create_dir_all(&package_dir).expect("create package directory");
    fs::write(outside.join("desc"), "%NAME%\nevil\n\n%VERSION%\n1-1\n")
        .expect("write outside metadata");
    symlink(outside.join("desc"), root.join("desc-link")).expect("create in-root link");
    symlink(root.join("desc-link"), package_dir.join("desc")).expect("create nested metadata link");

    let target = ResolvedTarget::new(&root).expect("resolve target");
    let error = ArchPackageDbProvider
        .installed(&target, None)
        .expect_err("nested metadata symlink must be rejected");
    assert!(matches!(error, SystemError::PathEscape { .. }));
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(outside);
}

#[cfg(unix)]
#[test]
#[allow(clippy::expect_used)]
fn pacman_database_accepts_in_root_metadata_symlink() {
    use std::os::unix::fs::symlink;
    let root = temp_root("pacman-inside-link");
    let package_dir = root.join("var/lib/pacman/local/demo-1-1");
    fs::create_dir_all(&package_dir).expect("create package directory");
    fs::create_dir_all(root.join("var/lib/pacman/real")).expect("create metadata directory");
    fs::write(root.join("var/lib/pacman/real/desc"), "%NAME%\ndemo\n\n%VERSION%\n1-1\n")
        .expect("write metadata");
    symlink("../../real/desc", package_dir.join("desc")).expect("create in-root metadata link");

    let target = ResolvedTarget::new(&root).expect("resolve target");
    let installed = ArchPackageDbProvider.installed(&target, None).expect("read package db");
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].name.as_str(), "demo");
    let _ = fs::remove_dir_all(root);
}

struct FixedPackages;

#[allow(clippy::expect_used)]
impl PackageProvider for FixedPackages {
    fn installed(
        &self,
        _target: &ResolvedTarget,
        _requested: Option<&[PackageName]>,
    ) -> Result<Vec<PackageObservation>, SystemError> {
        Ok(vec![PackageObservation {
            name: PackageName::new("fixed-package").expect("valid package"),
            installed: true,
            version: Some("1-1".into()),
        }])
    }
}

struct UnusedFiles;

impl FileProvider for UnusedFiles {
    fn inspect(
        &self,
        _target: &ResolvedTarget,
        _relative_path: &Path,
    ) -> Result<FileObservation, SystemError> {
        Err(SystemError::Unavailable("file inspection"))
    }
}

struct FixedServices;

impl ServiceProvider for FixedServices {
    fn inspect(
        &self,
        _target: &ResolvedTarget,
        service: &ServiceName,
    ) -> Result<ServiceObservation, SystemError> {
        Ok(ServiceObservation { name: service.clone(), enabled: Some(true), active: Some(false) })
    }
}

#[test]
#[allow(clippy::expect_used)]
fn inspector_uses_injected_providers_and_respects_scope() {
    let root = temp_root("injected-providers");
    let target = TargetContext::setup(root.clone(), None).expect("target context");
    let providers = SystemProviders::new(
        Arc::new(FixedPackages),
        Arc::new(UnusedFiles),
        Arc::new(FixedServices),
    );
    let inspector = ArchSystemInspector::new(providers);
    let service = ServiceName::new("demo.service").expect("valid service");
    let scope =
        InspectionScope { operating_system: false, packages: None, services: vec![service] };

    let snapshot = inspector.inspect(&target, &scope).expect("inspect target");
    assert!(snapshot.os.is_none());
    assert_eq!(snapshot.packages.len(), 1);
    assert_eq!(snapshot.packages[0].name.as_str(), "fixed-package");
    assert!(snapshot.packages[0].installed);
    assert_eq!(snapshot.services.len(), 1);
    assert_eq!(snapshot.services[0].enabled, Some(true));
    assert_eq!(snapshot.services[0].active, Some(false));
    let _ = fs::remove_dir_all(root);
}
