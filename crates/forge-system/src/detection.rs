//! Read-only operating-system and package inspection.
use crate::{
    error::SystemError,
    providers::SystemProviders,
    target::{ResolvedTarget, TargetArea},
};
use forge_domain::{OperatingSystemInfo, PackageName, ServiceName, SystemSnapshot, TargetContext};
use std::{fs, path::Path};

/// None for packages means all installed packages; Some(empty) means none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectionScope {
    pub operating_system: bool,
    pub packages: Option<Vec<PackageName>>,
    pub services: Vec<ServiceName>,
}
impl Default for InspectionScope {
    fn default() -> Self {
        Self { operating_system: true, packages: Some(Vec::new()), services: Vec::new() }
    }
}
impl InspectionScope {
    pub fn operating_system() -> Self {
        Self::default()
    }
    pub fn packages(names: Option<Vec<PackageName>>) -> Self {
        Self { operating_system: false, packages: names, services: Vec::new() }
    }
    pub fn services(names: Vec<ServiceName>) -> Self {
        Self { operating_system: false, packages: Some(Vec::new()), services: names }
    }
    pub fn all() -> Self {
        Self { operating_system: true, packages: None, services: Vec::new() }
    }
}
pub trait SystemInspector: Send + Sync {
    fn inspect(
        &self,
        target: &TargetContext,
        scope: &InspectionScope,
    ) -> Result<SystemSnapshot, SystemError>;
}
#[derive(Clone)]
pub struct ArchSystemInspector {
    providers: SystemProviders,
}
impl Default for ArchSystemInspector {
    fn default() -> Self {
        Self { providers: SystemProviders::arch() }
    }
}
impl ArchSystemInspector {
    pub fn new(providers: SystemProviders) -> Self {
        Self { providers }
    }
}
impl SystemInspector for ArchSystemInspector {
    fn inspect(
        &self,
        target: &TargetContext,
        scope: &InspectionScope,
    ) -> Result<SystemSnapshot, SystemError> {
        let resolved = ResolvedTarget::from_context(target, TargetArea::System)?;
        let mut snapshot = SystemSnapshot::default();
        if scope.operating_system {
            snapshot.os = read_os_release(&resolved)?;
        }
        match &scope.packages {
            Some(names) if !names.is_empty() => {
                snapshot.packages = self.providers.packages.installed(&resolved, Some(names))?
            }
            None => snapshot.packages = self.providers.packages.installed(&resolved, None)?,
            Some(_) => {}
        }
        for service in &scope.services {
            snapshot.services.push(self.providers.services.inspect(&resolved, service)?);
        }
        Ok(snapshot)
    }
}
fn read_os_release(target: &ResolvedTarget) -> Result<Option<OperatingSystemInfo>, SystemError> {
    for relative in ["etc/os-release", "usr/lib/os-release"] {
        let path = target.resolve(relative)?;
        match fs::read_to_string(&path) {
            Ok(contents) => return parse_os_release(&path, &contents).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(source) => return Err(SystemError::io("read os-release", path, source)),
        }
    }
    Ok(None)
}
fn parse_os_release(path: &Path, contents: &str) -> Result<OperatingSystemInfo, SystemError> {
    let mut id = None;
    let mut version = None;
    for (index, line) in contents.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, raw)) = line.split_once('=') else {
            return Err(SystemError::InvalidData {
                path: path.to_path_buf(),
                field: "os-release",
                reason: format!("line {} has no '=' separator", index + 1),
            });
        };
        let value = parse_os_release_value(raw).ok_or_else(|| SystemError::InvalidData {
            path: path.to_path_buf(),
            field: "os-release",
            reason: format!("line {} has invalid quoting", index + 1),
        })?;
        match key {
            "ID" => id = Some(value),
            "VERSION_ID" => version = Some(value),
            _ => {}
        }
    }
    Ok(OperatingSystemInfo { id, version, architecture: None })
}
fn parse_os_release_value(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if let Some(inner) = raw.strip_prefix('"') {
        let inner = inner.strip_suffix('"')?;
        let mut result = String::with_capacity(inner.len());
        let mut characters = inner.chars();
        while let Some(character) = characters.next() {
            if character == '\\' {
                match characters.next()? {
                    '"' => result.push('"'),
                    '\\' => result.push('\\'),
                    '$' => result.push('$'),
                    '`' => result.push('`'),
                    // os-release defines only the escapes above; preserve
                    // unknown sequences literally instead of dropping data.
                    other => {
                        result.push('\\');
                        result.push(other);
                    }
                }
            } else {
                result.push(character);
            }
        }
        Some(result)
    } else if let Some(inner) = raw.strip_prefix('\'') {
        Some(inner.strip_suffix('\'')?.to_owned())
    } else if raw.chars().any(char::is_whitespace) {
        None
    } else {
        Some(raw.to_owned())
    }
}
#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn parses_os_release_without_shell_evaluation() {
        let info = parse_os_release(
            Path::new("etc/os-release"),
            "ID=arch\nVERSION_ID=rolling\nNAME=\"Arch Linux\"\n",
        )
        .expect("parse fixture");
        assert_eq!(info.id.as_deref(), Some("arch"));
        assert_eq!(info.version.as_deref(), Some("rolling"));
        assert_eq!(info.architecture, None);
    }
    #[test]
    fn rejects_malformed_os_release_lines() {
        assert!(matches!(
            parse_os_release(Path::new("os-release"), "ID arch\n"),
            Err(SystemError::InvalidData { .. })
        ));
    }
    #[test]
    fn rejects_unclosed_quotes() {
        assert!(parse_os_release_value("\"Arch Linux").is_none());
    }
    #[test]
    fn parses_quoted_values_and_preserves_unknown_escapes() {
        assert_eq!(
            parse_os_release_value("\"Arch \\\"Linux\\\"\"").as_deref(),
            Some("Arch \"Linux\"")
        );
        assert_eq!(parse_os_release_value("\"a\\\\b\"").as_deref(), Some("a\\b"));
        assert_eq!(parse_os_release_value("\"cost \\$5\"").as_deref(), Some("cost $5"));
        assert_eq!(parse_os_release_value("\"keep \\n\"").as_deref(), Some("keep \\n"));
        assert_eq!(parse_os_release_value("'arch linux'").as_deref(), Some("arch linux"));
        assert_eq!(parse_os_release_value("unquoted").as_deref(), Some("unquoted"));
        assert_eq!(parse_os_release_value("unquoted value"), None);
    }
    #[test]
    fn ignores_comments_and_blank_lines() {
        let info = parse_os_release(
            Path::new("os-release"),
            "# comment\n\nID=\"arch\"\nVERSION_ID='rolling'\n",
        )
        .expect("parse fixture");
        assert_eq!(info.id.as_deref(), Some("arch"));
        assert_eq!(info.version.as_deref(), Some("rolling"));
    }
}
