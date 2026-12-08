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
const PACMAN_LOCAL_DB: &str = "var/lib/pacman/local";

#[derive(Debug, Default, Clone, Copy)]
pub struct ArchPackageDbProvider;
impl PackageProvider for ArchPackageDbProvider {
    fn installed(
        &self,
        target: &ResolvedTarget,
        requested: Option<&[PackageName]>,
    ) -> Result<Vec<PackageObservation>, SystemError> {
        let db_path = target.resolve(PACMAN_LOCAL_DB)?;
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
                package_dirs.push(entry.file_name());
            }
        }
        package_dirs.sort();
        let mut installed = std::collections::BTreeMap::new();
        for package_dir in package_dirs {
            // Rebuild the path relative to the selected root instead of
            // stripping it from a directory entry, so a target prefix (for
            // example a home area) is never applied twice.
            let relative_desc = Path::new(PACMAN_LOCAL_DB).join(&package_dir).join("desc");
            let safe_desc_path = target.resolve(&relative_desc)?;
            let contents = fs::read_to_string(&safe_desc_path).map_err(|source| {
                SystemError::io("read pacman package metadata", &safe_desc_path, source)
            })?;
            let (name, version) = parse_pacman_desc(&safe_desc_path, &contents)?;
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
const SYSTEMCTL_PATH: &str = "/usr/bin/systemctl";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SystemctlAction {
    Enabled,
    Active,
}

impl SystemctlAction {
    fn argument(self) -> &'static str {
        match self {
            Self::Enabled => "is-enabled",
            Self::Active => "is-active",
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
        let executable = Path::new(SYSTEMCTL_PATH);
        let enabled = query_systemctl(executable, SystemctlAction::Enabled, service.as_str())?;
        let active = query_systemctl(executable, SystemctlAction::Active, service.as_str())?;
        Ok(ServiceObservation { name: service.clone(), enabled, active })
    }
}

fn query_systemctl(
    executable: &Path,
    action: SystemctlAction,
    service: &str,
) -> Result<Option<bool>, SystemError> {
    let output = Command::new(executable)
        .arg(action.argument())
        .arg(service)
        .output()
        .map_err(|source| systemctl_spawn_error(executable, source))?;
    interpret_systemctl(action, output.status.code(), &String::from_utf8_lossy(&output.stdout))
}

fn systemctl_spawn_error(executable: &Path, source: std::io::Error) -> SystemError {
    if source.kind() == std::io::ErrorKind::NotFound {
        SystemError::Unavailable("systemctl")
    } else {
        SystemError::io("execute systemctl", executable, source)
    }
}

fn interpret_systemctl(
    action: SystemctlAction,
    code: Option<i32>,
    stdout: &str,
) -> Result<Option<bool>, SystemError> {
    let Some(code) = code else {
        return Err(SystemError::CommandFailed { program: "systemctl", status: None });
    };
    let state = stdout.trim();
    Ok(match action {
        // LSB exit codes: 0 means active/reloading, 3 means not running,
        // 4 means the unit file was not found.
        SystemctlAction::Active => match code {
            0 => Some(true),
            3 => Some(false),
            _ => None,
        },
        // 0 means systemd considers the unit enabled (including static,
        // alias, indirect and generated units). 4 means the unit file does
        // not exist. 1 is ambiguous between a definite non-enabled state and
        // a failed query, so only a recognised state becomes `false`.
        SystemctlAction::Enabled => match code {
            0 => Some(true),
            1 if is_not_enabled_state(state) => Some(false),
            _ => None,
        },
    })
}

fn is_not_enabled_state(state: &str) -> bool {
    matches!(state, "disabled" | "masked" | "masked-runtime" | "linked" | "linked-runtime")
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
    #[test]
    fn interprets_active_exit_codes_conservatively() {
        let active = SystemctlAction::Active;
        assert_eq!(interpret_systemctl(active, Some(0), "active\n").expect("query"), Some(true));
        assert_eq!(interpret_systemctl(active, Some(0), "reloading\n").expect("query"), Some(true));
        assert_eq!(interpret_systemctl(active, Some(3), "inactive\n").expect("query"), Some(false));
        assert_eq!(interpret_systemctl(active, Some(3), "failed\n").expect("query"), Some(false));
        // Unit not found (LSB 4) and command failures stay unknown.
        assert_eq!(interpret_systemctl(active, Some(4), "inactive\n").expect("query"), None);
        assert_eq!(interpret_systemctl(active, Some(1), "").expect("query"), None);
    }
    #[test]
    fn interprets_enabled_exit_codes_conservatively() {
        let enabled = SystemctlAction::Enabled;
        assert_eq!(interpret_systemctl(enabled, Some(0), "enabled\n").expect("query"), Some(true));
        assert_eq!(interpret_systemctl(enabled, Some(0), "static\n").expect("query"), Some(true));
        assert_eq!(
            interpret_systemctl(enabled, Some(1), "disabled\n").expect("query"),
            Some(false)
        );
        assert_eq!(interpret_systemctl(enabled, Some(1), "masked\n").expect("query"), Some(false));
        assert_eq!(interpret_systemctl(enabled, Some(1), "linked\n").expect("query"), Some(false));
        // Not-found, unrecognised states and empty output are unknown, not false.
        assert_eq!(interpret_systemctl(enabled, Some(4), "not-found\n").expect("query"), None);
        assert_eq!(interpret_systemctl(enabled, Some(1), "not-found\n").expect("query"), None);
        assert_eq!(interpret_systemctl(enabled, Some(1), "").expect("query"), None);
        assert_eq!(interpret_systemctl(enabled, Some(1), "bad\n").expect("query"), None);
        assert_eq!(interpret_systemctl(enabled, Some(2), "enabled\n").expect("query"), None);
    }
    #[test]
    fn signal_termination_is_a_command_failure() {
        let error = interpret_systemctl(SystemctlAction::Active, None, "")
            .expect_err("signal termination must fail");
        assert!(matches!(error, SystemError::CommandFailed { status: None, .. }));
    }
    #[test]
    fn missing_systemctl_is_reported_as_unavailable() {
        let error = query_systemctl(
            Path::new("/nonexistent/forge-systemctl"),
            SystemctlAction::Active,
            "example.service",
        )
        .expect_err("missing executable must fail");
        assert!(matches!(error, SystemError::Unavailable("systemctl")));
    }
}
