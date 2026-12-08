//! Temporary definition trees used by the integration tests.

#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// A temporary directory tree that is removed when the test finishes.
pub struct TempTree {
    root: PathBuf,
}

impl TempTree {
    pub fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut root = std::env::temp_dir();
        root.push(format!("forge-components-{}-{sequence}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temporary definition root");
        Self { root }
    }

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Write a file relative to the root, creating parent directories.
    pub fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create definition directory");
        }
        fs::write(&path, contents).expect("write definition file");
        path
    }

    pub fn create_dir(&self, relative: &str) -> PathBuf {
        let path = self.root.join(relative);
        fs::create_dir_all(&path).expect("create definition directory");
        path
    }

    pub fn remove_dir(&self, relative: &str) {
        fs::remove_dir_all(self.root.join(relative)).expect("remove definition directory");
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

pub const PROFILE: &str = r#"
schema_version = 1
id = "minimal"
name = "Minimal"
components = ["base"]
"#;

pub const COMPONENT: &str = r#"
schema_version = 1
id = "base"
name = "Base system"

[desired_state]
packages = ["git"]
"#;

pub const PRESET: &str = r#"
schema_version = 1
id = "uefi-ext4"
name = "UEFI + ext4"
"#;

/// A tree containing one valid profile, component and preset.
pub fn valid_tree(label: &str) -> TempTree {
    let tree = TempTree::new(label);
    tree.write("profiles/minimal.toml", PROFILE);
    tree.write("components/base.toml", COMPONENT);
    tree.write("presets/uefi-ext4.toml", PRESET);
    tree
}

pub fn profile_document(id: &str, components: &[&str]) -> String {
    let components = components
        .iter()
        .map(|component| format!("\"{component}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"Profile {id}\"\ncomponents = [{components}]\n"
    )
}

pub fn component_document(id: &str, dependencies: &[&str], conflicts: &[&str]) -> String {
    let list = |values: &[&str]| {
        values.iter().map(|value| format!("\"{value}\"")).collect::<Vec<_>>().join(", ")
    };
    format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"Component {id}\"\n\
         dependencies = [{}]\nconflicts = [{}]\n",
        list(dependencies),
        list(conflicts)
    )
}

pub fn preset_document(id: &str) -> String {
    format!("schema_version = 1\nid = \"{id}\"\nname = \"Preset {id}\"\n")
}

pub fn component_with_desired_state(id: &str, desired_state: &str) -> String {
    format!(
        "schema_version = 1\nid = \"{id}\"\nname = \"Component {id}\"\n\n[desired_state]\n{desired_state}\n"
    )
}
