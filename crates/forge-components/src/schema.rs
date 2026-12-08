//! Versioned TOML documents and their conversion into canonical domain values.
//!
//! The DTOs in this module are private: other crates consume the validated
//! `forge_domain` values produced from them. Every field is converted through a
//! domain constructor so that TOML cannot introduce a value the domain would
//! reject.

use std::{collections::BTreeSet, path::Path};

use forge_domain::{
    ComponentDefinition, ComponentId, DesiredFile, DesiredService, DesiredState,
    InstallationPreset, PackageName, PresetId, Profile, ProfileId, ServiceName,
};
use serde::Deserialize;

use crate::error::{DefinitionError, DefinitionKind, ReferenceKind};

/// The only schema version understood by this build.
///
/// A document declaring another version is rejected instead of being
/// interpreted with the current rules.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// Upper bound for human-readable names. Display names are not identifiers and
/// may contain spaces, but unbounded values are rejected.
const MAX_NAME_CHARS: usize = 200;

/// Minimal view of a document used to reject an unsupported version before the
/// full, strict parse. Without it, a newer document would fail with a
/// confusing "unknown field" error instead of a version error.
#[derive(Debug, Deserialize)]
struct SchemaHeader {
    schema_version: u32,
}

/// Reject a document whose schema version this build does not implement.
pub(crate) fn check_schema_version(
    text: &str,
    kind: DefinitionKind,
    path: &Path,
) -> Result<(), DefinitionError> {
    let header: SchemaHeader = toml::from_str(text).map_err(|source| DefinitionError::Parse {
        kind,
        path: path.to_path_buf(),
        source,
    })?;
    ensure_supported_version(header.schema_version, kind, path)
}

fn ensure_supported_version(
    version: u32,
    kind: DefinitionKind,
    path: &Path,
) -> Result<(), DefinitionError> {
    if version == SUPPORTED_SCHEMA_VERSION {
        return Ok(());
    }
    Err(DefinitionError::UnsupportedSchemaVersion {
        kind,
        path: path.to_path_buf(),
        version,
        supported: SUPPORTED_SCHEMA_VERSION,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProfileDocument {
    schema_version: u32,
    id: String,
    name: String,
    description: Option<String>,
    #[serde(default)]
    components: Vec<String>,
}

impl ProfileDocument {
    pub(crate) fn into_domain(self, path: &Path) -> Result<Profile, DefinitionError> {
        let kind = DefinitionKind::Profile;
        ensure_supported_version(self.schema_version, kind, path)?;
        let id = ProfileId::new(self.id).map_err(|source| invalid(kind, path, source))?;
        validate_name(kind, path, &self.name)?;
        let components = component_references(
            kind,
            path,
            id.as_str(),
            None,
            ReferenceKind::Component,
            self.components,
        )?;
        Ok(Profile { id, name: self.name, description: self.description, components })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ComponentDocument {
    schema_version: u32,
    id: String,
    name: String,
    description: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default)]
    conflicts: Vec<String>,
    #[serde(default)]
    desired_state: DesiredStateDocument,
}

impl ComponentDocument {
    pub(crate) fn into_domain(self, path: &Path) -> Result<ComponentDefinition, DefinitionError> {
        let kind = DefinitionKind::Component;
        ensure_supported_version(self.schema_version, kind, path)?;
        let id = ComponentId::new(self.id).map_err(|source| invalid(kind, path, source))?;
        validate_name(kind, path, &self.name)?;
        let dependencies = component_references(
            kind,
            path,
            id.as_str(),
            Some(&id),
            ReferenceKind::Dependency,
            self.dependencies,
        )?;
        let conflicts = component_references(
            kind,
            path,
            id.as_str(),
            Some(&id),
            ReferenceKind::Conflict,
            self.conflicts,
        )?;
        let desired_state = self.desired_state.into_domain(path, &id)?;
        Ok(ComponentDefinition {
            id,
            name: self.name,
            description: self.description,
            dependencies,
            conflicts,
            desired_state,
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DesiredStateDocument {
    #[serde(default)]
    packages: Vec<String>,
    #[serde(default)]
    files: Vec<DesiredFileDocument>,
    #[serde(default)]
    services: Vec<DesiredServiceDocument>,
}

impl DesiredStateDocument {
    fn into_domain(
        self,
        path: &Path,
        owner: &ComponentId,
    ) -> Result<DesiredState, DefinitionError> {
        let kind = DefinitionKind::Component;

        let mut seen_packages = BTreeSet::new();
        let mut packages = Vec::with_capacity(self.packages.len());
        for value in self.packages {
            let package = PackageName::new(value).map_err(|source| invalid(kind, path, source))?;
            if !seen_packages.insert(package.clone()) {
                return Err(duplicate(kind, path, owner, ReferenceKind::Package, &package));
            }
            packages.push(package);
        }

        let mut seen_files = BTreeSet::new();
        let mut files = Vec::with_capacity(self.files.len());
        for file in self.files {
            let desired = DesiredFile::new(file.source, file.destination)
                .map_err(|source| invalid(kind, path, source))?;
            let reference = format!("{} -> {}", desired.source(), desired.destination());
            if !seen_files.insert((desired.source().to_owned(), desired.destination().to_owned())) {
                return Err(duplicate(kind, path, owner, ReferenceKind::File, &reference));
            }
            files.push(desired);
        }

        let mut seen_services = BTreeSet::new();
        let mut services = Vec::with_capacity(self.services.len());
        for service in self.services {
            let name =
                ServiceName::new(service.name).map_err(|source| invalid(kind, path, source))?;
            if !seen_services.insert(name.clone()) {
                return Err(duplicate(kind, path, owner, ReferenceKind::Service, &name));
            }
            services.push(DesiredService { name, enabled: service.enabled });
        }

        Ok(DesiredState { packages, files, services })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DesiredFileDocument {
    source: String,
    destination: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DesiredServiceDocument {
    name: String,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PresetDocument {
    schema_version: u32,
    id: String,
    name: String,
    description: Option<String>,
}

impl PresetDocument {
    pub(crate) fn into_domain(self, path: &Path) -> Result<InstallationPreset, DefinitionError> {
        let kind = DefinitionKind::Preset;
        ensure_supported_version(self.schema_version, kind, path)?;
        let id = PresetId::new(self.id).map_err(|source| invalid(kind, path, source))?;
        validate_name(kind, path, &self.name)?;
        Ok(InstallationPreset { id, name: self.name, description: self.description })
    }
}

fn invalid(
    kind: DefinitionKind,
    path: &Path,
    source: forge_domain::DomainError,
) -> DefinitionError {
    DefinitionError::InvalidDefinition { kind, path: path.to_path_buf(), source }
}

fn duplicate(
    kind: DefinitionKind,
    path: &Path,
    owner: &ComponentId,
    reference_kind: ReferenceKind,
    reference: &dyn std::fmt::Display,
) -> DefinitionError {
    DefinitionError::DuplicateReference {
        kind,
        path: path.to_path_buf(),
        id: owner.to_string(),
        reference_kind,
        reference: reference.to_string(),
    }
}

/// Convert a list of component identifiers, rejecting invalid values,
/// duplicates and, when the document declares them, a reference to itself.
///
/// `owner` is the identifier used in error messages; `self_id` is present only
/// for components, which must not depend on or conflict with themselves.
fn component_references(
    kind: DefinitionKind,
    path: &Path,
    owner: &str,
    self_id: Option<&ComponentId>,
    role: ReferenceKind,
    values: Vec<String>,
) -> Result<Vec<ComponentId>, DefinitionError> {
    let mut seen = BTreeSet::new();
    let mut ids = Vec::with_capacity(values.len());
    for value in values {
        let id = ComponentId::new(value).map_err(|source| invalid(kind, path, source))?;
        if self_id == Some(&id) {
            return Err(DefinitionError::SelfReference {
                kind,
                path: path.to_path_buf(),
                id: owner.to_owned(),
                reference_kind: role,
            });
        }
        if !seen.insert(id.clone()) {
            return Err(DefinitionError::DuplicateReference {
                kind,
                path: path.to_path_buf(),
                id: owner.to_owned(),
                reference_kind: role,
                reference: id.to_string(),
            });
        }
        ids.push(id);
    }
    Ok(ids)
}

fn validate_name(kind: DefinitionKind, path: &Path, name: &str) -> Result<(), DefinitionError> {
    let reason = if name.trim().is_empty() {
        Some("must not be empty")
    } else if name != name.trim() {
        Some("must not have leading or trailing whitespace")
    } else if name.chars().count() > MAX_NAME_CHARS {
        Some("must be at most 200 characters")
    } else if name.chars().any(char::is_control) {
        Some("must not contain control characters")
    } else {
        None
    };
    match reason {
        Some(reason) => {
            Err(DefinitionError::InvalidName { kind, path: path.to_path_buf(), reason })
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;

    fn path() -> &'static Path {
        Path::new("components/example.toml")
    }

    fn parse<T: serde::de::DeserializeOwned>(text: &str) -> T {
        toml::from_str(text).expect("document should parse")
    }

    #[test]
    fn component_document_converts_to_domain() {
        let text = r#"
schema_version = 1
id = "base"
name = "Base system"
description = "Core packages."
dependencies = ["core"]
conflicts = ["legacy"]

[desired_state]
packages = ["git", "vim"]

[[desired_state.files]]
source = "files/gitconfig"
destination = ".config/git/config"

[[desired_state.services]]
name = "NetworkManager.service"
enabled = true
"#;
        let component =
            parse::<ComponentDocument>(text).into_domain(path()).expect("valid component");

        assert_eq!(component.id.as_str(), "base");
        assert_eq!(component.dependencies[0].as_str(), "core");
        assert_eq!(component.conflicts[0].as_str(), "legacy");
        assert_eq!(component.desired_state.packages.len(), 2);
        assert_eq!(component.desired_state.files[0].source(), "files/gitconfig");
        assert_eq!(component.desired_state.files[0].destination(), ".config/git/config");
        assert_eq!(component.desired_state.services[0].name.as_str(), "NetworkManager.service");
        assert!(component.desired_state.services[0].enabled);
    }

    #[test]
    fn profile_document_converts_to_domain() {
        let text = r#"
schema_version = 1
id = "minimal"
name = "Minimal"
components = ["base", "shell"]
"#;
        let profile = parse::<ProfileDocument>(text).into_domain(path()).expect("valid profile");
        assert_eq!(profile.id.as_str(), "minimal");
        assert_eq!(profile.description, None);
        assert_eq!(profile.components.len(), 2);
    }

    #[test]
    fn preset_document_converts_to_domain() {
        let text = r#"
schema_version = 1
id = "uefi-ext4"
name = "UEFI + ext4"
description = "Single-disk layout."
"#;
        let preset = parse::<PresetDocument>(text).into_domain(path()).expect("valid preset");
        assert_eq!(preset.id.as_str(), "uefi-ext4");
        assert_eq!(preset.description.as_deref(), Some("Single-disk layout."));
    }

    #[test]
    fn conversion_rejects_unsupported_schema_versions() {
        let text = "schema_version = 2\nid = \"base\"\nname = \"Base\"\n";
        assert!(matches!(
            check_schema_version(text, DefinitionKind::Component, path()),
            Err(DefinitionError::UnsupportedSchemaVersion { version: 2, supported: 1, .. })
        ));

        let document =
            parse::<ProfileDocument>("schema_version = 9\nid = \"minimal\"\nname = \"Minimal\"\n");
        assert!(matches!(
            document.into_domain(path()),
            Err(DefinitionError::UnsupportedSchemaVersion { version: 9, .. })
        ));
    }

    #[test]
    fn invalid_field_values_are_reported_as_domain_errors() {
        let text = "schema_version = 1\nid = \"../escape\"\nname = \"Escape\"\n";
        let error = parse::<ProfileDocument>(text).into_domain(path()).expect_err("invalid id");
        assert!(matches!(error, DefinitionError::InvalidDefinition { .. }));

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[desired_state]
packages = ["Vim"]
"#;
        let error =
            parse::<ComponentDocument>(text).into_domain(path()).expect_err("invalid package name");
        assert!(matches!(
            error,
            DefinitionError::InvalidDefinition {
                source: forge_domain::DomainError::InvalidValue { kind: "package name", .. },
                ..
            }
        ));

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[desired_state]
services = [{ name = "foo/bar", enabled = true }]
"#;
        assert!(parse::<ComponentDocument>(text).into_domain(path()).is_err());

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[[desired_state.files]]
source = "../outside"
destination = ".config/app"
"#;
        assert!(matches!(
            parse::<ComponentDocument>(text).into_domain(path()),
            Err(DefinitionError::InvalidDefinition { .. })
        ));
    }

    #[test]
    fn empty_and_malformed_names_are_rejected() {
        for name in ["", "   ", " padded", "padded ", "line\nbreak"] {
            let document = parse::<PresetDocument>(&format!(
                "schema_version = 1\nid = \"preset\"\nname = {name:?}\n"
            ));
            assert!(
                matches!(document.into_domain(path()), Err(DefinitionError::InvalidName { .. })),
                "should reject name {name:?}"
            );
        }

        let long = "a".repeat(MAX_NAME_CHARS + 1);
        let document = parse::<PresetDocument>(&format!(
            "schema_version = 1\nid = \"preset\"\nname = {long:?}\n"
        ));
        assert!(matches!(document.into_domain(path()), Err(DefinitionError::InvalidName { .. })));
    }

    #[test]
    fn duplicate_and_self_references_are_rejected() {
        let text =
            "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = [\"base\"]\n";
        assert!(matches!(
            parse::<ComponentDocument>(text).into_domain(path()),
            Err(DefinitionError::SelfReference { reference_kind: ReferenceKind::Dependency, .. })
        ));

        let text = "schema_version = 1\nid = \"base\"\nname = \"Base\"\nconflicts = [\"base\"]\n";
        assert!(matches!(
            parse::<ComponentDocument>(text).into_domain(path()),
            Err(DefinitionError::SelfReference { reference_kind: ReferenceKind::Conflict, .. })
        ));

        let text = "schema_version = 1\nid = \"minimal\"\nname = \"Minimal\"\ncomponents = [\"base\", \"base\"]\n";
        assert!(matches!(
            parse::<ProfileDocument>(text).into_domain(path()),
            Err(DefinitionError::DuplicateReference {
                reference_kind: ReferenceKind::Component,
                ..
            })
        ));
    }

    #[test]
    fn duplicate_desired_state_entries_are_rejected() {
        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[desired_state]
packages = ["git", "git"]
"#;
        assert!(matches!(
            parse::<ComponentDocument>(text).into_domain(path()),
            Err(DefinitionError::DuplicateReference { reference_kind: ReferenceKind::Package, .. })
        ));

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[desired_state]
services = [
  { name = "NetworkManager.service", enabled = true },
  { name = "NetworkManager.service", enabled = false },
]
"#;
        assert!(matches!(
            parse::<ComponentDocument>(text).into_domain(path()),
            Err(DefinitionError::DuplicateReference { reference_kind: ReferenceKind::Service, .. })
        ));

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[[desired_state.files]]
source = "files/config"
destination = ".config/app"

[[desired_state.files]]
source = "files/config"
destination = ".config/app"
"#;
        assert!(matches!(
            parse::<ComponentDocument>(text).into_domain(path()),
            Err(DefinitionError::DuplicateReference { reference_kind: ReferenceKind::File, .. })
        ));
    }

    #[test]
    fn strict_documents_reject_unknown_fields() {
        let text = "schema_version = 1\nid = \"base\"\nname = \"Base\"\nscript = \"rm -rf /\"\n";
        assert!(toml::from_str::<ComponentDocument>(text).is_err());

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[desired_state]
packages = ["git"]
hooks = ["true"]
"#;
        assert!(toml::from_str::<ComponentDocument>(text).is_err());

        let text = r#"
schema_version = 1
id = "base"
name = "Base"

[[desired_state.files]]
source = "files/config"
destination = ".config/app"
mode = "0644"
"#;
        assert!(toml::from_str::<ComponentDocument>(text).is_err());
    }

    #[test]
    fn required_fields_are_enforced() {
        assert!(
            toml::from_str::<ProfileDocument>("id = \"minimal\"\nname = \"Minimal\"\n").is_err()
        );
        assert!(
            toml::from_str::<ProfileDocument>("schema_version = 1\nname = \"Minimal\"\n").is_err()
        );
        assert!(
            toml::from_str::<ComponentDocument>(
                "schema_version = 1\nid = \"base\"\nname = \"Base\"\n[[desired_state.services]]\nname = \"a.service\"\n"
            )
            .is_err()
        );
    }
}
