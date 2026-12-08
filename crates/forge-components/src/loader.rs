//! Deterministic, root-contained discovery and parsing of definition files.
//!
//! Loading is deliberately shallow: only `<root>/profiles`, `<root>/components`
//! and `<root>/presets` are read, and only regular `*.toml` files inside them.
//! Paths are canonicalized and checked against the canonical definition root
//! before any file is opened, so a symlink cannot pull content from outside the
//! selected tree.
//!
//! This is a lexical/filesystem containment check performed once, immediately
//! before reading. Definitions are static repository content, so an adversarial
//! rename race between canonicalization and the read is out of scope; a future
//! privileged consumer would need `openat`-style handling instead.

use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use serde::de::DeserializeOwned;

use crate::{
    error::{DefinitionError, DefinitionKind},
    schema::check_schema_version,
};

/// A discovered definition file.
#[derive(Debug, Clone)]
pub(crate) struct DefinitionFile {
    /// Canonical absolute path that was verified to be inside the root.
    pub(crate) canonical: PathBuf,
    /// Path relative to the definition root, used in user-facing errors.
    pub(crate) relative: PathBuf,
}

/// Resolve the definition root to a canonical directory.
pub(crate) fn canonical_root(root: &Path) -> Result<PathBuf, DefinitionError> {
    let canonical = fs::canonicalize(root)
        .map_err(|source| DefinitionError::RootUnavailable { path: root.to_path_buf(), source })?;
    let metadata = fs::metadata(&canonical)
        .map_err(|source| DefinitionError::RootUnavailable { path: root.to_path_buf(), source })?;
    if !metadata.is_dir() {
        return Err(DefinitionError::RootNotDirectory { path: root.to_path_buf() });
    }
    Ok(canonical)
}

/// Collect the `.toml` files of one definition directory in a deterministic
/// order.
pub(crate) fn definition_files(
    root: &Path,
    kind: DefinitionKind,
) -> Result<Vec<DefinitionFile>, DefinitionError> {
    let directory = root.join(kind.directory());
    let canonical_directory = match fs::canonicalize(&directory) {
        Ok(path) => path,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(DefinitionError::MissingDirectory { kind, path: directory });
        }
        Err(source) => {
            return Err(DefinitionError::DirectoryUnavailable { kind, path: directory, source });
        }
    };
    if !canonical_directory.starts_with(root) {
        return Err(DefinitionError::DirectoryOutsideRoot {
            kind,
            path: canonical_directory,
            root: root.to_path_buf(),
        });
    }

    let entries = fs::read_dir(&canonical_directory).map_err(|source| {
        DefinitionError::DirectoryUnavailable { kind, path: canonical_directory.clone(), source }
    })?;

    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| DefinitionError::DirectoryUnavailable {
            kind,
            path: canonical_directory.clone(),
            source,
        })?;
        let file_name = entry.file_name();
        let path = entry.path();
        // Check the extension on the raw file name so that unrelated files
        // with non-UTF-8 names are ignored rather than treated as definitions.
        if path.extension() != Some(OsStr::new("toml")) {
            continue;
        }
        let Some(name) = file_name.to_str() else {
            return Err(DefinitionError::NonUtf8FileName { path });
        };

        let canonical = fs::canonicalize(&path).map_err(|source| {
            DefinitionError::FileUnavailable { kind, path: path.clone(), source }
        })?;
        if !canonical.starts_with(root) {
            return Err(DefinitionError::FileOutsideRoot {
                kind,
                path: canonical,
                root: root.to_path_buf(),
            });
        }
        let metadata = fs::metadata(&canonical).map_err(|source| {
            DefinitionError::FileUnavailable { kind, path: canonical.clone(), source }
        })?;
        if !metadata.is_file() {
            return Err(DefinitionError::NotAFile { kind, path: canonical });
        }

        let relative = match canonical_directory.strip_prefix(root) {
            Ok(parent) => parent.join(name),
            Err(_) => PathBuf::from(name),
        };
        files.push(DefinitionFile { canonical, relative });
    }

    files.sort_by(|left, right| left.relative.cmp(&right.relative));
    Ok(files)
}

/// Read one definition file and deserialize it into its private document type.
///
/// The schema version is checked before the strict parse so that a document
/// written for a newer version reports a version error instead of an
/// "unknown field" error.
pub(crate) fn read_document<T: DeserializeOwned>(
    file: &DefinitionFile,
    kind: DefinitionKind,
) -> Result<T, DefinitionError> {
    let text = fs::read_to_string(&file.canonical).map_err(|source| DefinitionError::FileRead {
        kind,
        path: file.relative.clone(),
        source,
    })?;
    check_schema_version(&text, kind, &file.relative)?;
    toml::from_str(&text).map_err(|source| DefinitionError::Parse {
        kind,
        path: file.relative.clone(),
        source,
    })
}
