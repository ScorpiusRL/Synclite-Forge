//! Loading, validation and integrity tests for `DefinitionRegistry`.

#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::{error::Error as _, fs, path::Path};

use forge_components::{DefinitionError, DefinitionKind, DefinitionRegistry, ReferenceKind};
use forge_domain::{ComponentId, PresetId, ProfileId};
use support::{
    TempTree, component_document, component_with_desired_state, preset_document, profile_document,
    valid_tree,
};

fn profile_id(value: &str) -> ProfileId {
    ProfileId::new(value).expect("valid profile id")
}

fn component_id(value: &str) -> ComponentId {
    ComponentId::new(value).expect("valid component id")
}

fn preset_id(value: &str) -> PresetId {
    PresetId::new(value).expect("valid preset id")
}

fn load(tree: &TempTree) -> DefinitionRegistry {
    DefinitionRegistry::load(tree.path()).expect("registry should load")
}

#[test]
fn loads_a_complete_definition_set() {
    let tree = valid_tree("complete");
    let registry = load(&tree);

    let profile = registry.profile(&profile_id("minimal")).expect("profile should exist");
    assert_eq!(profile.name, "Minimal");
    assert_eq!(profile.components, vec![component_id("base")]);

    let component = registry.component(&component_id("base")).expect("component should exist");
    assert_eq!(component.desired_state.packages[0].as_str(), "git");

    let preset = registry.preset(&preset_id("uefi-ext4")).expect("preset should exist");
    assert_eq!(preset.name, "UEFI + ext4");

    assert!(registry.root().is_absolute());
    assert_eq!(registry.profiles().count(), 1);
    assert_eq!(registry.components().count(), 1);
    assert_eq!(registry.presets().count(), 1);
}

#[test]
fn lookups_return_none_for_unknown_identifiers() {
    let tree = valid_tree("missing-lookup");
    let registry = load(&tree);

    assert!(registry.profile(&profile_id("absent")).is_none());
    assert!(registry.component(&component_id("absent")).is_none());
    assert!(registry.preset(&preset_id("absent")).is_none());
}

#[test]
fn iterators_yield_definitions_in_identifier_order() {
    let tree = valid_tree("ordering");
    tree.write("profiles/alpha.toml", &profile_document("alpha", &["base"]));
    tree.write("profiles/zulu.toml", &profile_document("zulu", &["base"]));

    let registry = load(&tree);
    let profiles: Vec<&str> = registry.profiles().map(|profile| profile.id.as_str()).collect();
    assert_eq!(profiles, ["alpha", "minimal", "zulu"]);
}

#[test]
fn non_toml_entries_are_ignored() {
    let tree = valid_tree("ignored");
    tree.write("profiles/README.md", "not a definition");
    tree.write("components/notes.txt", "not a definition");
    tree.write("profiles/upper.TOML", "not a definition");
    tree.create_dir("presets/nested");

    let registry = load(&tree);
    assert_eq!(registry.profiles().count(), 1);
    assert_eq!(registry.presets().count(), 1);
}

#[test]
fn a_missing_root_is_reported() {
    let tree = TempTree::new("missing-root");
    let missing = tree.path().join("absent");

    let error = DefinitionRegistry::load(&missing).expect_err("root does not exist");
    assert!(matches!(error, DefinitionError::RootUnavailable { .. }));
    assert!(error.source().is_some());
}

#[test]
fn a_root_that_is_not_a_directory_is_reported() {
    let tree = TempTree::new("root-file");
    let file = tree.write("definitions", "not a directory");

    let error = DefinitionRegistry::load(&file).expect_err("root is a file");
    assert!(matches!(error, DefinitionError::RootNotDirectory { .. }));
}

#[test]
fn missing_required_directories_are_reported() {
    for (directory, kind) in [
        ("profiles", DefinitionKind::Profile),
        ("components", DefinitionKind::Component),
        ("presets", DefinitionKind::Preset),
    ] {
        let tree = valid_tree("missing-directory");
        tree.remove_dir(directory);

        let error = DefinitionRegistry::load(tree.path()).expect_err("directory is missing");
        assert!(
            matches!(&error, DefinitionError::MissingDirectory { kind: actual, .. } if *actual == kind),
            "unexpected error for {directory}: {error}"
        );
    }
}

#[test]
fn duplicate_definitions_are_rejected() {
    let tree = valid_tree("duplicate-profile");
    tree.write("profiles/another.toml", &profile_document("minimal", &["base"]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate profile");
    assert!(matches!(
        error,
        DefinitionError::DuplicateDefinition { kind: DefinitionKind::Profile, ref id, .. } if id == "minimal"
    ));

    let tree = valid_tree("duplicate-component");
    tree.write("components/another.toml", &component_document("base", &[], &[]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate component");
    assert!(matches!(
        error,
        DefinitionError::DuplicateDefinition { kind: DefinitionKind::Component, ref id, .. } if id == "base"
    ));

    let tree = valid_tree("duplicate-preset");
    tree.write("presets/another.toml", &preset_document("uefi-ext4"));
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate preset");
    assert!(matches!(
        error,
        DefinitionError::DuplicateDefinition { kind: DefinitionKind::Preset, ref id, .. } if id == "uefi-ext4"
    ));
}

#[test]
fn profiles_must_reference_existing_components() {
    let tree = valid_tree("missing-profile-component");
    tree.write("profiles/minimal.toml", &profile_document("minimal", &["base", "ghost"]));

    let error = DefinitionRegistry::load(tree.path()).expect_err("missing component");
    assert!(matches!(
        error,
        DefinitionError::MissingReference {
            kind: DefinitionKind::Profile,
            reference_kind: ReferenceKind::Component,
            ref reference,
            ..
        } if reference == "ghost"
    ));
}

#[test]
fn dependencies_and_conflicts_must_reference_existing_components() {
    let tree = valid_tree("missing-dependency");
    tree.write("components/base.toml", &component_document("base", &["ghost"], &[]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("missing dependency");
    assert!(matches!(
        error,
        DefinitionError::MissingReference {
            kind: DefinitionKind::Component,
            reference_kind: ReferenceKind::Dependency,
            ref reference,
            ..
        } if reference == "ghost"
    ));

    let tree = valid_tree("missing-conflict");
    tree.write("components/base.toml", &component_document("base", &[], &["ghost"]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("missing conflict");
    assert!(matches!(
        error,
        DefinitionError::MissingReference {
            kind: DefinitionKind::Component,
            reference_kind: ReferenceKind::Conflict,
            ref reference,
            ..
        } if reference == "ghost"
    ));
}

#[test]
fn a_component_cannot_reference_itself() {
    let tree = valid_tree("self-dependency");
    tree.write("components/base.toml", &component_document("base", &["base"], &[]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("self dependency");
    assert!(matches!(
        error,
        DefinitionError::SelfReference { reference_kind: ReferenceKind::Dependency, .. }
    ));

    let tree = valid_tree("self-conflict");
    tree.write("components/base.toml", &component_document("base", &[], &["base"]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("self conflict");
    assert!(matches!(
        error,
        DefinitionError::SelfReference { reference_kind: ReferenceKind::Conflict, .. }
    ));
}

#[test]
fn repeated_references_are_rejected() {
    let tree = valid_tree("duplicate-profile-reference");
    tree.write("profiles/minimal.toml", &profile_document("minimal", &["base", "base"]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate component reference");
    assert!(matches!(
        error,
        DefinitionError::DuplicateReference { reference_kind: ReferenceKind::Component, .. }
    ));

    let tree = valid_tree("duplicate-dependency");
    tree.write("components/core.toml", &component_document("core", &[], &[]));
    tree.write("components/base.toml", &component_document("base", &["core", "core"], &[]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate dependency");
    assert!(matches!(
        error,
        DefinitionError::DuplicateReference { reference_kind: ReferenceKind::Dependency, .. }
    ));
}

#[test]
fn duplicate_desired_state_entries_are_rejected() {
    let tree = valid_tree("duplicate-package");
    tree.write(
        "components/base.toml",
        &component_with_desired_state("base", "packages = [\"git\", \"git\"]"),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate package");
    assert!(matches!(
        error,
        DefinitionError::DuplicateReference { reference_kind: ReferenceKind::Package, .. }
    ));

    let tree = valid_tree("duplicate-service");
    tree.write(
        "components/base.toml",
        &component_with_desired_state(
            "base",
            "services = [\n  { name = \"sddm.service\", enabled = true },\n  { name = \"sddm.service\", enabled = false },\n]",
        ),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate service");
    assert!(matches!(
        error,
        DefinitionError::DuplicateReference { reference_kind: ReferenceKind::Service, .. }
    ));

    let tree = valid_tree("duplicate-file");
    tree.write(
        "components/base.toml",
        &component_with_desired_state(
            "base",
            "files = [\n  { source = \"files/a\", destination = \".config/a\" },\n  { source = \"files/a\", destination = \".config/a\" },\n]",
        ),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("duplicate file");
    assert!(matches!(
        error,
        DefinitionError::DuplicateReference { reference_kind: ReferenceKind::File, .. }
    ));
}

#[test]
fn definition_order_does_not_change_the_result() {
    let first = valid_tree("order-first");
    first.write("profiles/workstation.toml", &profile_document("workstation", &["base", "shell"]));
    first.write("components/shell.toml", &component_document("shell", &["base"], &[]));

    let second = TempTree::new("order-second");
    second.write(
        "profiles/zz-workstation.toml",
        &profile_document("workstation", &["base", "shell"]),
    );
    second.write("components/aa-shell.toml", &component_document("shell", &["base"], &[]));
    second.write("profiles/aa-minimal.toml", &profile_document("minimal", &["base"]));
    second.write("components/zz-base.toml", &component_document("base", &[], &[]));
    second.write("presets/zz-ext4.toml", &preset_document("uefi-ext4"));

    let first = load(&first);
    let second = load(&second);

    let ids = |registry: &DefinitionRegistry| {
        registry.profiles().map(|profile| profile.id.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(ids(&first), ids(&second));
    assert_eq!(
        first.profile(&profile_id("workstation")).expect("profile").components,
        second.profile(&profile_id("workstation")).expect("profile").components
    );
    assert_eq!(
        first.component(&component_id("shell")).expect("component").dependencies,
        second.component(&component_id("shell")).expect("component").dependencies
    );
}

#[test]
fn a_failed_load_never_returns_a_registry() {
    let tree = valid_tree("no-partial");
    tree.write("profiles/valid.toml", &profile_document("valid", &["base"]));
    tree.write("components/broken.toml", "schema_version = 1\nid =\n");

    let error = DefinitionRegistry::load(tree.path()).expect_err("one document is broken");
    assert!(matches!(error, DefinitionError::Parse { .. }));
}

#[test]
fn malformed_toml_is_reported_with_its_cause() {
    let tree = valid_tree("malformed");
    tree.write("profiles/minimal.toml", "schema_version = 1\nid = \n");

    let error = DefinitionRegistry::load(tree.path()).expect_err("invalid TOML");
    match &error {
        DefinitionError::Parse { kind, path, .. } => {
            assert_eq!(*kind, DefinitionKind::Profile);
            assert_eq!(path, Path::new("profiles/minimal.toml"));
        }
        other => panic!("unexpected error: {other}"),
    }
    assert!(error.source().is_some(), "the TOML cause must be preserved");
}

#[test]
fn unsupported_schema_versions_are_reported_before_unknown_fields() {
    let tree = valid_tree("schema-version");
    tree.write(
        "components/future.toml",
        "schema_version = 2\nid = \"future\"\nname = \"Future\"\ninstall_command = \"echo hi\"\n",
    );

    let error = DefinitionRegistry::load(tree.path()).expect_err("unsupported version");
    assert!(matches!(
        error,
        DefinitionError::UnsupportedSchemaVersion {
            kind: DefinitionKind::Component,
            version: 2,
            supported: 1,
            ..
        }
    ));
}

#[test]
fn strict_schema_rejects_unknown_fields() {
    let tree = valid_tree("unknown-field");
    tree.write(
        "profiles/minimal.toml",
        "schema_version = 1\nid = \"minimal\"\nname = \"Minimal\"\ncomponents = [\"base\"]\nscript = \"rm -rf /\"\n",
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("unknown field");
    assert!(matches!(error, DefinitionError::Parse { .. }));

    let tree = valid_tree("unknown-desired-field");
    tree.write(
        "components/base.toml",
        &component_with_desired_state("base", "packages = [\"git\"]\nhooks = [\"true\"]"),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("unknown desired-state field");
    assert!(matches!(error, DefinitionError::Parse { .. }));
}

#[test]
fn missing_required_fields_are_rejected() {
    let tree = valid_tree("missing-field");
    tree.write("profiles/minimal.toml", "schema_version = 1\nname = \"Minimal\"\n");

    let error = DefinitionRegistry::load(tree.path()).expect_err("missing id");
    assert!(matches!(error, DefinitionError::Parse { .. }));
}

#[test]
fn invalid_identifiers_and_names_are_rejected() {
    let tree = valid_tree("invalid-id");
    tree.write("profiles/minimal.toml", &profile_document("../escape", &["base"]));
    let error = DefinitionRegistry::load(tree.path()).expect_err("invalid identifier");
    assert!(matches!(
        error,
        DefinitionError::InvalidDefinition {
            source: forge_domain::DomainError::InvalidIdentifier { .. },
            ..
        }
    ));

    let tree = valid_tree("invalid-name");
    tree.write(
        "presets/uefi-ext4.toml",
        "schema_version = 1\nid = \"uefi-ext4\"\nname = \"   \"\n",
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("blank name");
    assert!(matches!(error, DefinitionError::InvalidName { .. }));
}

#[test]
fn invalid_desired_state_values_are_rejected() {
    let tree = valid_tree("invalid-package");
    tree.write(
        "components/base.toml",
        &component_with_desired_state("base", "packages = [\"Vim\"]"),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("invalid package");
    assert!(matches!(
        error,
        DefinitionError::InvalidDefinition {
            source: forge_domain::DomainError::InvalidValue { kind: "package name", .. },
            ..
        }
    ));

    let tree = valid_tree("invalid-service");
    tree.write(
        "components/base.toml",
        &component_with_desired_state(
            "base",
            "services = [{ name = \"foo/bar\", enabled = true }]",
        ),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("invalid service");
    assert!(matches!(
        error,
        DefinitionError::InvalidDefinition {
            source: forge_domain::DomainError::InvalidValue { kind: "service name", .. },
            ..
        }
    ));

    let tree = valid_tree("traversal-source");
    tree.write(
        "components/base.toml",
        &component_with_desired_state(
            "base",
            "files = [{ source = \"../outside\", destination = \".config/app\" }]",
        ),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("traversal source");
    assert!(matches!(
        error,
        DefinitionError::InvalidDefinition {
            source: forge_domain::DomainError::InvalidValue { kind: "desired file source", .. },
            ..
        }
    ));

    let tree = valid_tree("absolute-destination");
    tree.write(
        "components/base.toml",
        &component_with_desired_state(
            "base",
            "files = [{ source = \"files/app\", destination = \"/etc/app\" }]",
        ),
    );
    let error = DefinitionRegistry::load(tree.path()).expect_err("absolute destination");
    assert!(matches!(
        error,
        DefinitionError::InvalidDefinition {
            source: forge_domain::DomainError::InvalidValue {
                kind: "desired file destination",
                ..
            },
            ..
        }
    ));
}

#[test]
fn an_entry_that_is_a_directory_is_rejected() {
    let tree = valid_tree("toml-directory");
    tree.create_dir("presets/nested.toml");

    let error = DefinitionRegistry::load(tree.path()).expect_err("directory named .toml");
    assert!(matches!(error, DefinitionError::NotAFile { kind: DefinitionKind::Preset, .. }));
}

#[cfg(unix)]
#[test]
fn a_symlinked_file_outside_the_root_is_rejected() {
    use std::os::unix::fs::symlink;

    let outside = TempTree::new("outside-file");
    let outside_profile = outside.write("outside.toml", &profile_document("outside", &["base"]));

    let tree = valid_tree("symlink-file");
    symlink(&outside_profile, tree.path().join("profiles/leak.toml")).expect("create symlink");

    let error = DefinitionRegistry::load(tree.path()).expect_err("symlink escapes the root");
    assert!(matches!(
        error,
        DefinitionError::FileOutsideRoot { kind: DefinitionKind::Profile, .. }
    ));
}

#[cfg(unix)]
#[test]
fn a_symlinked_directory_outside_the_root_is_rejected() {
    use std::os::unix::fs::symlink;

    let outside = TempTree::new("outside-directory");
    outside.write("components/base.toml", &component_document("base", &[], &[]));

    let tree = valid_tree("symlink-directory");
    tree.remove_dir("components");
    symlink(outside.path().join("components"), tree.path().join("components"))
        .expect("create symlink");

    let error = DefinitionRegistry::load(tree.path()).expect_err("directory symlink escapes");
    assert!(matches!(
        error,
        DefinitionError::DirectoryOutsideRoot { kind: DefinitionKind::Component, .. }
    ));
}

#[cfg(unix)]
#[test]
fn a_symlink_that_stays_inside_the_root_is_allowed() {
    use std::os::unix::fs::symlink;

    let tree = valid_tree("symlink-inside");
    tree.write("shared/common.toml", &profile_document("common", &["base"]));
    symlink(tree.path().join("shared/common.toml"), tree.path().join("profiles/common.toml"))
        .expect("create symlink");

    let registry = load(&tree);
    assert!(registry.profile(&profile_id("common")).is_some());
}

#[cfg(unix)]
#[test]
fn non_utf8_file_names_are_rejected() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let tree = valid_tree("non-utf8");
    let name = OsString::from_vec(b"bad\xffname.toml".to_vec());
    fs::write(tree.path().join("profiles").join(&name), profile_document("bad", &["base"]))
        .expect("write file with non-UTF-8 name");

    let error = DefinitionRegistry::load(tree.path()).expect_err("non-UTF-8 name");
    assert!(matches!(error, DefinitionError::NonUtf8FileName { .. }));
}

#[cfg(unix)]
#[test]
fn non_utf8_non_toml_entries_are_ignored() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let tree = valid_tree("non-utf8-ignored");
    let name = OsString::from_vec(b"notes\xff.txt".to_vec());
    fs::write(tree.path().join("profiles").join(&name), "not a definition")
        .expect("write unrelated file");

    let registry = load(&tree);
    assert_eq!(registry.profiles().count(), 1);
}

#[cfg(unix)]
#[test]
fn unreadable_files_are_reported() {
    use std::os::unix::fs::PermissionsExt;

    let tree = valid_tree("unreadable");
    let path = tree.write("profiles/locked.toml", &profile_document("locked", &["base"]));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).expect("chmod");

    let readable = fs::read_to_string(&path).is_ok();
    let result = DefinitionRegistry::load(tree.path());
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));

    if readable {
        // Running with privileges that bypass file permissions; nothing to assert.
        return;
    }
    let error = result.expect_err("unreadable file");
    assert!(matches!(error, DefinitionError::FileRead { kind: DefinitionKind::Profile, .. }));
}

#[test]
fn repository_definitions_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let registry = DefinitionRegistry::load(&root).expect("repository definitions should load");

    let minimal = registry.profile(&profile_id("minimal")).expect("minimal profile");
    assert_eq!(minimal.components, vec![component_id("base"), component_id("shell")]);

    let shell = registry.component(&component_id("shell")).expect("shell component");
    assert_eq!(shell.dependencies, vec![component_id("base")]);
    assert_eq!(shell.conflicts, vec![component_id("zsh")]);
    assert_eq!(shell.desired_state.files.len(), 1);
    assert_eq!(shell.desired_state.files[0].destination(), ".config/fish/config.fish");

    let base = registry.component(&component_id("base")).expect("base component");
    assert_eq!(base.desired_state.packages.len(), 2);
    assert!(base.desired_state.services[0].enabled);

    assert!(registry.preset(&preset_id("uefi-ext4")).is_some());
    assert!(registry.component(&component_id("zsh")).is_some());
    assert!(registry.profile(&profile_id("workstation")).is_some());
}
