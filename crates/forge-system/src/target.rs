//! Explicit, canonical filesystem targets and containment checks.
use crate::error::SystemError;
use forge_domain::TargetContext;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetArea {
    System,
    Home,
    Live,
}

/// Canonical target root plus an optional in-root prefix (for a target user's home).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTarget {
    root: PathBuf,
    prefix: PathBuf,
}

impl ResolvedTarget {
    pub fn from_context(context: &TargetContext, area: TargetArea) -> Result<Self, SystemError> {
        match area {
            TargetArea::System => Self::new(context.target_root()),
            TargetArea::Live => {
                let root = context.live_root().ok_or_else(|| SystemError::InvalidTarget {
                    path: context.target_root().to_path_buf(),
                    reason: "Live environment is available only in Full Install".into(),
                })?;
                Self::new(root)
            }
            TargetArea::Home => {
                let user = context.user().ok_or_else(|| SystemError::InvalidTarget {
                    path: context.target_root().to_path_buf(),
                    reason: "TargetHome requires a target user".into(),
                })?;
                let relative =
                    user.home().strip_prefix("/").map_err(|_| SystemError::InvalidTarget {
                        path: user.home().to_path_buf(),
                        reason: "target home must be absolute".into(),
                    })?;
                let mut target = Self::new(context.target_root())?;
                validate_relative(relative)?;
                target.prefix = relative.to_path_buf();
                Ok(target)
            }
        }
    }

    pub fn new(root: impl AsRef<Path>) -> Result<Self, SystemError> {
        let requested = root.as_ref();
        let canonical = fs::canonicalize(requested)
            .map_err(|source| SystemError::io("canonicalize target root", requested, source))?;
        let metadata = fs::metadata(&canonical)
            .map_err(|source| SystemError::io("inspect target root", &canonical, source))?;
        if !metadata.is_dir() {
            return Err(SystemError::InvalidTarget {
                path: canonical,
                reason: "target root is not a directory".into(),
            });
        }
        Ok(Self { root: canonical, prefix: PathBuf::new() })
    }

    /// The canonical containment root, not the optional home subdirectory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a relative path and reject existing symlinks that escape root.
    /// The original path is retained after its canonical destination is checked,
    /// so callers can distinguish an in-root symlink from its target.
    /// Missing suffixes are retained after canonicalizing their nearest existing ancestor.
    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<PathBuf, SystemError> {
        let relative = relative.as_ref();
        validate_relative(relative)?;
        let candidate = self.root.join(&self.prefix).join(relative);
        match fs::canonicalize(&candidate) {
            Ok(canonical) => {
                ensure_contained(&self.root, &canonical)?;
                Ok(candidate)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut ancestor = candidate.as_path();
                let mut missing = Vec::new();
                loop {
                    match fs::canonicalize(ancestor) {
                        Ok(canonical_ancestor) => {
                            ensure_contained(&self.root, &canonical_ancestor)?;
                            let mut resolved = canonical_ancestor;
                            for component in missing.iter().rev() {
                                resolved.push(component);
                            }
                            ensure_contained(&self.root, &resolved)?;
                            return Ok(candidate);
                        }
                        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
                            let name = ancestor.file_name().ok_or_else(|| {
                                SystemError::io("resolve managed path", &candidate, source)
                            })?;
                            missing.push(name.to_os_string());
                            ancestor = ancestor.parent().ok_or_else(|| {
                                SystemError::InvalidManagedPath(relative.to_path_buf())
                            })?;
                        }
                        Err(source) => {
                            return Err(SystemError::io(
                                "canonicalize managed path ancestor",
                                ancestor,
                                source,
                            ));
                        }
                    }
                }
            }
            Err(source) => Err(SystemError::io("canonicalize managed path", candidate, source)),
        }
    }
}

fn validate_relative(path: &Path) -> Result<(), SystemError> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Err(SystemError::InvalidManagedPath(path.to_path_buf()));
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(SystemError::InvalidManagedPath(path.to_path_buf()));
        }
    }
    Ok(())
}
fn ensure_contained(root: &Path, candidate: &Path) -> Result<(), SystemError> {
    if candidate.starts_with(root) {
        Ok(())
    } else {
        Err(SystemError::PathEscape { path: candidate.to_path_buf(), root: root.to_path_buf() })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use forge_domain::{TargetContext, TargetUser};
    use std::{fs, path::PathBuf};
    fn temp_root(label: &str) -> PathBuf {
        let path = std::env::temp_dir()
            .join(format!("synclite-forge-system-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create test root");
        path
    }
    #[test]
    fn resolves_existing_and_missing_paths_inside_root() {
        let root = temp_root("resolve");
        fs::create_dir_all(root.join("etc")).expect("create etc");
        fs::write(root.join("etc/os-release"), "ID=arch").expect("write fixture");
        let target = ResolvedTarget::new(&root).expect("resolve root");
        assert_eq!(
            target.resolve("etc/os-release").expect("existing"),
            root.join("etc/os-release")
        );
        assert_eq!(
            target.resolve("home/test/.config").expect("missing"),
            root.join("home/test/.config")
        );
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn resolves_missing_target_home_inside_target_root() {
        let root = temp_root("home");
        let user = TargetUser::new("tester", "/home/tester").expect("user");
        let context = TargetContext::setup(root.clone(), Some(user)).expect("context");
        let target = ResolvedTarget::from_context(&context, TargetArea::Home).expect("home target");
        assert_eq!(target.resolve(".config").expect("home path"), root.join("home/tester/.config"));
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn rejects_absolute_and_parent_paths() {
        let root = temp_root("reject");
        let target = ResolvedTarget::new(&root).expect("resolve root");
        assert!(matches!(target.resolve("../outside"), Err(SystemError::InvalidManagedPath(_))));
        assert!(matches!(target.resolve("/etc/passwd"), Err(SystemError::InvalidManagedPath(_))));
        let _ = fs::remove_dir_all(root);
    }
    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape() {
        use std::os::unix::fs::symlink;
        let root = temp_root("link-root");
        let outside = temp_root("link-outside");
        fs::write(outside.join("secret"), "no").expect("fixture");
        symlink(&outside, root.join("escape")).expect("symlink");
        let target = ResolvedTarget::new(&root).expect("resolve root");
        assert!(matches!(target.resolve("escape/secret"), Err(SystemError::PathEscape { .. })));
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }
}
