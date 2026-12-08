//! Structured errors produced while loading declarative definitions.
//!
//! Every failure names the kind of definition, the file relative to the
//! definition root and, where applicable, the offending identifier. Lower-level
//! causes (I/O, TOML, domain validation) are preserved as [`source`].
//!
//! [`source`]: std::error::Error::source

use std::{fmt, io, path::PathBuf};

use forge_domain::DomainError;

/// The kind of definition document handled by this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DefinitionKind {
    Profile,
    Component,
    Preset,
}

impl DefinitionKind {
    /// Directory name relative to the definition root.
    pub const fn directory(self) -> &'static str {
        match self {
            Self::Profile => "profiles",
            Self::Component => "components",
            Self::Preset => "presets",
        }
    }
}

impl fmt::Display for DefinitionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Profile => "profile",
            Self::Component => "component",
            Self::Preset => "preset",
        };
        f.write_str(name)
    }
}

/// A reference declared by a definition document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceKind {
    /// A component selected by a profile.
    Component,
    /// A component required by another component.
    Dependency,
    /// A component declared incompatible with another component.
    Conflict,
    /// A package named in a component's desired state.
    Package,
    /// A service named in a component's desired state.
    Service,
    /// A managed file named in a component's desired state.
    File,
}

impl fmt::Display for ReferenceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Component => "component",
            Self::Dependency => "dependency",
            Self::Conflict => "conflict",
            Self::Package => "package",
            Self::Service => "service",
            Self::File => "file",
        };
        f.write_str(name)
    }
}

/// Failure to load and validate a set of definitions.
///
/// Variants deliberately separate problems that a definition author can fix
/// (structure, version, identifiers, references) from problems with the
/// environment (missing or unreadable files).
#[derive(Debug, thiserror::Error)]
pub enum DefinitionError {
    #[error("definition root {path:?} cannot be resolved: {source}")]
    RootUnavailable {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("definition root {path:?} is not a directory")]
    RootNotDirectory { path: PathBuf },

    #[error("required {kind} directory {path:?} is missing")]
    MissingDirectory { kind: DefinitionKind, path: PathBuf },

    #[error("cannot read {kind} directory {path:?}: {source}")]
    DirectoryUnavailable {
        kind: DefinitionKind,
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("{kind} directory {path:?} resolves outside the definition root {root:?}")]
    DirectoryOutsideRoot { kind: DefinitionKind, path: PathBuf, root: PathBuf },

    #[error("definition file {path:?} has a name that is not valid UTF-8")]
    NonUtf8FileName { path: PathBuf },

    #[error("cannot resolve {kind} definition {path:?}: {source}")]
    FileUnavailable {
        kind: DefinitionKind,
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("{kind} definition {path:?} resolves outside the definition root {root:?}")]
    FileOutsideRoot { kind: DefinitionKind, path: PathBuf, root: PathBuf },

    #[error("{kind} definition {path:?} is not a regular file")]
    NotAFile { kind: DefinitionKind, path: PathBuf },

    #[error("cannot read {kind} definition {path:?}: {source}")]
    FileRead {
        kind: DefinitionKind,
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("cannot parse {kind} definition {path:?}: {source}")]
    Parse {
        kind: DefinitionKind,
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error(
        "{kind} definition {path:?} uses unsupported schema_version {version}; \
         this build supports version {supported}"
    )]
    UnsupportedSchemaVersion { kind: DefinitionKind, path: PathBuf, version: u32, supported: u32 },

    #[error("invalid {kind} definition {path:?}: {source}")]
    InvalidDefinition {
        kind: DefinitionKind,
        path: PathBuf,
        #[source]
        source: DomainError,
    },

    #[error("{kind} definition {path:?} has an invalid name: {reason}")]
    InvalidName { kind: DefinitionKind, path: PathBuf, reason: &'static str },

    #[error("duplicate {kind} definition {id:?} in {path:?}; already defined in {first_path:?}")]
    DuplicateDefinition { kind: DefinitionKind, path: PathBuf, id: String, first_path: PathBuf },

    #[error("{kind} {id:?} in {path:?} references missing {reference_kind} {reference:?}")]
    MissingReference {
        kind: DefinitionKind,
        path: PathBuf,
        id: String,
        reference_kind: ReferenceKind,
        reference: String,
    },

    #[error("{kind} {id:?} in {path:?} repeats {reference_kind} {reference:?}")]
    DuplicateReference {
        kind: DefinitionKind,
        path: PathBuf,
        id: String,
        reference_kind: ReferenceKind,
        reference: String,
    },

    #[error("{kind} {id:?} in {path:?} declares a {reference_kind} on itself")]
    SelfReference { kind: DefinitionKind, path: PathBuf, id: String, reference_kind: ReferenceKind },
}
