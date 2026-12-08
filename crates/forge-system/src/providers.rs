//! Read-only provider interfaces and conservative local adapters.
//! Mutating providers are intentionally withheld until the D-011 privilege boundary is decided.
use crate::{error::SystemError, target::ResolvedTarget};
use forge_domain::{PackageName, PackageObservation, ServiceName, ServiceObservation};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileObservation {
    pub path: PathBuf,
    pub exists: bool,
    pub is_file: bool,
    pub is_directory: bool,
    pub is_symlink: bool,
    pub size: Option<u64>,
}
pub trait PackageProvider: Send + Sync {
    fn installed(
        &self,
        target: &ResolvedTarget,
        requested: Option<&[PackageName]>,
    ) -> Result<Vec<PackageObservation>, SystemError>;
}
pub trait FileProvider: Send + Sync {
    fn inspect(
        &self,
        target: &ResolvedTarget,
        relative_path: &Path,
    ) -> Result<FileObservation, SystemError>;
}
pub trait ServiceProvider: Send + Sync {
    fn inspect(
        &self,
        target: &ResolvedTarget,
        service: &ServiceName,
    ) -> Result<ServiceObservation, SystemError>;
}
#[derive(Clone)]
pub struct SystemProviders {
    pub packages: Arc<dyn PackageProvider>,
    pub files: Arc<dyn FileProvider>,
    pub services: Arc<dyn ServiceProvider>,
}
impl SystemProviders {
    pub fn new(
        packages: Arc<dyn PackageProvider>,
        files: Arc<dyn FileProvider>,
        services: Arc<dyn ServiceProvider>,
    ) -> Self {
        Self { packages, files, services }
    }
    pub fn arch() -> Self {
        Self::new(
            Arc::new(ArchPackageDbProvider),
            Arc::new(LocalFileProvider),
            Arc::new(SystemdServiceProvider),
        )
    }
}
#[derive(Debug, Default, Clone, Copy)]
pub struct ArchPackageDbProvider;
impl PackageProvider for ArchPackageDbProvider {
    fn installed(
        &self,
        target: &ResolvedTarget,
        requested: Option<&[PackageName]>,
    ) -> Result<Vec<PackageObservation>, SystemError> {
        let db_path = target.resolve("var/lib/pacman/local")?;
        let entries = fs::read_dir(&db_path)
            .map_err(|source| SystemError::io("read pacman local database", &db_path, source))?;
        let mut package_dirs = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| {
                SystemError::io("read pacman database entry", &db_path, source)
            })?;
            let file_type = entry.file_type().map_err(|source| {
                SystemError::io("inspect pacman database entry", entry.path(), source)
            })?;
            if file_type.is_dir() {
                package_dirs.push(entry.path());
            }
        }
        package_dirs.sort();
        let mut installed = std::collections::BTreeMap::new();
        for package_dir in package_dirs {
            let desc_path = package_dir.join("desc");
            let relative_desc =
                desc_path.strip_prefix(target.root()).map_err(|_| SystemError::PathEscape {
                    path: desc_path.clone(),
                    root: target.root().to_path_buf(),
                })?;
            let safe_desc_path = target.resolve(relative_desc)?;
            let contents = fs::read_to_string(&safe_desc_path).map_err(|source| {
                SystemError::io("read pacman package metadata", &safe_desc_path, source)
            })?;
            let (name, version) = parse_pacman_desc(&desc_path, &contents)?;
            installed.insert(name, version);
        }
        Ok(match requested {
            Some(names) => names
                .iter()
                .map(|name| PackageObservation {
                    name: name.clone(),
                    installed: installed.contains_key(name),
                    version: installed.get(name).cloned(),
                })
                .collect(),
            None => installed
                .into_iter()
                .map(|(name, version)| PackageObservation {
                    name,
                    installed: true,
                    version: Some(version),
                })
                .collect(),
        })
    }
}
fn parse_pacman_desc(path: &Path, contents: &str) -> Result<(PackageName, String), SystemError> {
    let mut current = None;
    let mut name = None;
    let mut version = None;
    for line in contents.lines() {
        match line {
            "%NAME%" => current = Some("name"),
            "%VERSION%" => current = Some("version"),
            value if value.starts_with('%') && value.ends_with('%') => current = None,
            value if !value.is_empty() => match current {
                Some("name") if name.is_none() => name = Some(value.to_owned()),
                Some("version") if version.is_none() => version = Some(value.to_owned()),
                _ => {}
            },
            _ => {}
        }
    }
    let raw_name = name.ok_or_else(|| SystemError::InvalidData {
        path: path.to_path_buf(),
        field: "NAME",
        reason: "pacman desc record has no package name".into(),
    })?;
    let package_name = PackageName::new(raw_name).map_err(|error| SystemError::InvalidData {
        path: path.to_path_buf(),
        field: "NAME",
        reason: error.to_string(),
    })?;
    let version = version.filter(|value| !value.trim().is_empty()).ok_or_else(|| {
        SystemError::InvalidData {
            path: path.to_path_buf(),
            field: "VERSION",
            reason: "pacman desc record has no package version".into(),
        }
    })?;
    Ok((package_name, version))
}
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFileProvider;
impl FileProvider for LocalFileProvider {
    fn inspect(
        &self,
        target: &ResolvedTarget,
        relative_path: &Path,
    ) -> Result<FileObservation, SystemError> {
        let path = target.resolve(relative_path)?;
        match fs::symlink_metadata(&path) {
            Ok(metadata) => Ok(FileObservation {
                path,
                exists: true,
                is_file: metadata.is_file(),
                is_directory: metadata.is_dir(),
                is_symlink: metadata.file_type().is_symlink(),
                size: metadata.is_file().then_some(metadata.len()),
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(FileObservation {
                path,
                exists: false,
                is_file: false,
                is_directory: false,
                is_symlink: false,
                size: None,
            }),
            Err(source) => Err(SystemError::io("inspect managed file", path, source)),
        }
    }
}
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemdServiceProvider;
impl ServiceProvider for SystemdServiceProvider {
    fn inspect(
        &self,
        target: &ResolvedTarget,
        service: &ServiceName,
    ) -> Result<ServiceObservation, SystemError> {
        if target.root() != Path::new("/") {
            return Ok(ServiceObservation { name: service.clone(), enabled: None, active: None });
        }
        let enabled = systemctl_query("is-enabled", service.as_str())?;
        let active = systemctl_query("is-active", service.as_str())?;
        Ok(ServiceObservation { name: service.clone(), enabled, active })
    }
}
fn systemctl_query(action: &'static str, service: &str) -> Result<Option<bool>, SystemError> {
    let status = Command::new("/usr/bin/systemctl")
        .arg(action)
        .arg("--quiet")
        .arg(service)
        .status()
        .map_err(|source| SystemError::io("execute systemctl", "systemctl", source))?;
    match (action, status.code()) {
        (_, Some(0)) => Ok(Some(true)),
        ("is-enabled", Some(1)) | ("is-active", Some(3)) => Ok(Some(false)),
        (_, Some(_)) => Ok(None),
        (_, None) => Err(SystemError::CommandFailed { program: "systemctl", status: None }),
    }
}
#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn parses_pacman_desc_without_directory_name_heuristics() {
        let (name, version) = parse_pacman_desc(
            Path::new("fixture/desc"),
            "%NAME%\nlinux-firmware\n\n%VERSION%\n2026.01-1\n\n%BASE%\nlinux-firmware\n",
        )
        .expect("parse fixture");
        assert_eq!(name.as_str(), "linux-firmware");
        assert_eq!(version, "2026.01-1");
    }
    #[test]
    fn rejects_invalid_package_names_in_pacman_database() {
        let error =
            parse_pacman_desc(Path::new("fixture/desc"), "%NAME%\n--bad\n\n%VERSION%\n1-1\n")
                .expect_err("invalid name");
        assert!(matches!(error, SystemError::InvalidData { field: "NAME", .. }));
    }
}
