//! Immutable, validated registry of profiles, components and presets.
//!
//! A registry is built in one pass and either contains every definition the
//! root declares or the load fails; a partially validated registry is never
//! returned. Cross-definition references are resolved only after every file has
//! been read, so the order of files on disk cannot change the outcome.
//!
//! The registry checks that the declarations are internally consistent. It does
//! not resolve transitive dependencies, detect dependency cycles, analyse
//! conflicts for a request or build a plan; those belong to `forge-core`.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use forge_domain::{
    ComponentDefinition, ComponentId, InstallationPreset, PresetId, Profile, ProfileId,
};

use crate::{
    error::{DefinitionError, DefinitionKind, ReferenceKind},
    loader,
    schema::{ComponentDocument, PresetDocument, ProfileDocument},
};

/// A validated definition together with the file it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DefinitionEntry<T> {
    definition: T,
    source: PathBuf,
}

/// Immutable collection of every definition declared under one root.
///
/// The definition root must contain `profiles/`, `components/` and `presets/`
/// directories holding `*.toml` documents. See [`DefinitionRegistry::load`].
#[derive(Debug, Clone)]
pub struct DefinitionRegistry {
    root: PathBuf,
    profiles: BTreeMap<ProfileId, DefinitionEntry<Profile>>,
    components: BTreeMap<ComponentId, DefinitionEntry<ComponentDefinition>>,
    presets: BTreeMap<PresetId, DefinitionEntry<InstallationPreset>>,
}

impl DefinitionRegistry {
    /// Load and validate every definition under `root`.
    ///
    /// The root must contain the `profiles/`, `components/` and `presets/`
    /// directories. Only regular `*.toml` files directly inside those
    /// directories are read; other entries are ignored. Files are visited in
    /// sorted order and every path is canonicalized and confirmed to stay
    /// inside `root` before it is opened.
    ///
    /// # Errors
    ///
    /// Returns [`DefinitionError`] when the root or a required directory is
    /// unusable, when a file escapes the root, cannot be read or parsed, uses an
    /// unsupported schema version, contains an invalid value, duplicates an
    /// existing identifier or references a definition that does not exist.
    pub fn load(root: &Path) -> Result<Self, DefinitionError> {
        let root = loader::canonical_root(root)?;

        let mut profiles = BTreeMap::new();
        for file in loader::definition_files(&root, DefinitionKind::Profile)? {
            let document: ProfileDocument = loader::read_document(&file, DefinitionKind::Profile)?;
            let profile = document.into_domain(&file.relative)?;
            insert_definition(
                &mut profiles,
                profile.id.clone(),
                profile,
                &file.relative,
                DefinitionKind::Profile,
            )?;
        }

        let mut components = BTreeMap::new();
        for file in loader::definition_files(&root, DefinitionKind::Component)? {
            let document: ComponentDocument =
                loader::read_document(&file, DefinitionKind::Component)?;
            let component = document.into_domain(&file.relative)?;
            insert_definition(
                &mut components,
                component.id.clone(),
                component,
                &file.relative,
                DefinitionKind::Component,
            )?;
        }

        let mut presets = BTreeMap::new();
        for file in loader::definition_files(&root, DefinitionKind::Preset)? {
            let document: PresetDocument = loader::read_document(&file, DefinitionKind::Preset)?;
            let preset = document.into_domain(&file.relative)?;
            insert_definition(
                &mut presets,
                preset.id.clone(),
                preset,
                &file.relative,
                DefinitionKind::Preset,
            )?;
        }

        validate_references(&profiles, &components)?;

        Ok(Self { root, profiles, components, presets })
    }

    /// Canonical root these definitions were loaded from.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn profile(&self, id: &ProfileId) -> Option<&Profile> {
        self.profiles.get(id).map(|entry| &entry.definition)
    }

    pub fn component(&self, id: &ComponentId) -> Option<&ComponentDefinition> {
        self.components.get(id).map(|entry| &entry.definition)
    }

    pub fn preset(&self, id: &PresetId) -> Option<&InstallationPreset> {
        self.presets.get(id).map(|entry| &entry.definition)
    }

    /// Every profile in identifier order.
    pub fn profiles(&self) -> impl Iterator<Item = &Profile> {
        self.profiles.values().map(|entry| &entry.definition)
    }

    /// Every component in identifier order.
    pub fn components(&self) -> impl Iterator<Item = &ComponentDefinition> {
        self.components.values().map(|entry| &entry.definition)
    }

    /// Every installation preset in identifier order.
    pub fn presets(&self) -> impl Iterator<Item = &InstallationPreset> {
        self.presets.values().map(|entry| &entry.definition)
    }
}

fn insert_definition<K, V>(
    definitions: &mut BTreeMap<K, DefinitionEntry<V>>,
    key: K,
    definition: V,
    path: &Path,
    kind: DefinitionKind,
) -> Result<(), DefinitionError>
where
    K: Ord + ToString,
{
    if let Some(existing) = definitions.get(&key) {
        return Err(DefinitionError::DuplicateDefinition {
            kind,
            path: path.to_path_buf(),
            id: key.to_string(),
            first_path: existing.source.clone(),
        });
    }
    definitions.insert(key, DefinitionEntry { definition, source: path.to_path_buf() });
    Ok(())
}

/// Confirm that every reference declared by a profile or component points at a
/// component that exists in the registry.
fn validate_references(
    profiles: &BTreeMap<ProfileId, DefinitionEntry<Profile>>,
    components: &BTreeMap<ComponentId, DefinitionEntry<ComponentDefinition>>,
) -> Result<(), DefinitionError> {
    for entry in profiles.values() {
        for component in &entry.definition.components {
            if !components.contains_key(component) {
                return Err(missing_reference(
                    DefinitionKind::Profile,
                    &entry.source,
                    entry.definition.id.as_str(),
                    ReferenceKind::Component,
                    component.as_str(),
                ));
            }
        }
    }

    for entry in components.values() {
        let definition = &entry.definition;
        for dependency in &definition.dependencies {
            if !components.contains_key(dependency) {
                return Err(missing_reference(
                    DefinitionKind::Component,
                    &entry.source,
                    definition.id.as_str(),
                    ReferenceKind::Dependency,
                    dependency.as_str(),
                ));
            }
        }
        for conflict in &definition.conflicts {
            if !components.contains_key(conflict) {
                return Err(missing_reference(
                    DefinitionKind::Component,
                    &entry.source,
                    definition.id.as_str(),
                    ReferenceKind::Conflict,
                    conflict.as_str(),
                ));
            }
        }
    }

    Ok(())
}

fn missing_reference(
    kind: DefinitionKind,
    path: &Path,
    id: &str,
    reference_kind: ReferenceKind,
    reference: &str,
) -> DefinitionError {
    DefinitionError::MissingReference {
        kind,
        path: path.to_path_buf(),
        id: id.to_owned(),
        reference_kind,
        reference: reference.to_owned(),
    }
}
