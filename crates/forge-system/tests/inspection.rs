use std::{fs, path::PathBuf};

use forge_domain::{PackageName, ServiceName, TargetContext};
use forge_system::{
    ArchPackageDbProvider, ArchSystemInspector, InspectionScope, PackageProvider,
    ResolvedTarget, ServiceProvider, SystemInspector, SystemdServiceProvider,
};

fn temp_root(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "synclite-forge-system-integration-{label}-{}",
        std::process::id()
    ));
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
    fs::write(
        package_dir.join("desc"),
        "%NAME%\ndemo-package\n\n%VERSION%\n1.2-1\n",
    ).expect("write package metadata");

    let target = ResolvedTarget::new(&root).expect("resolve target");
    let provider = ArchPackageDbProvider;
    let installed = provider.installed(&target, None).expect("read package db");
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].name.as_str(), "demo-package");
    assert_eq!(installed[0].version.as_deref(), Some("1.2-1"));

    let requested = vec![PackageName::new("demo-package").expect("valid package"),
        PackageName::new("missing-package").expect("valid package")];
    let observed = provider.installed(&target, Some(&requested)).expect("query packages");
    assert_eq!(observed.len(), 2);
    assert!(observed[0].installed);
    assert!(!observed[1].installed);
    assert_eq!(observed[1].version, None);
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

    let snapshot = inspector.inspect(&target, &InspectionScope::operating_system())
        .expect("inspect target");
    let os = snapshot.os.expect("OS metadata");
    assert_eq!(os.id.as_deref(), Some("arch"));
    assert_eq!(os.version.as_deref(), Some("rolling"));
    assert!(snapshot.packages.is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
#[allow(clippy::expect_used)]
fn offline_service_state_is_unknown_not_false() {
    let root = temp_root("offline-service");
    let target = ResolvedTarget::new(&root).expect("resolve target");
    let service = ServiceName::new("example.service").expect("valid service");
    let observation = SystemdServiceProvider.inspect(&target, &service)
        .expect("offline inspection");
    assert_eq!(observation.enabled, None);
    assert_eq!(observation.active, None);
    let _ = fs::remove_dir_all(root);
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
    let error = ArchPackageDbProvider.installed(&target, None)
        .expect_err("metadata symlink must be rejected");
    assert!(matches!(error, forge_system::SystemError::PathEscape { .. }));
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(outside);
}
