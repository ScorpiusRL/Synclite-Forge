//! End-to-end tests for the read-only CLI.
//!
//! Every test runs the real binary against temporary definition and target
//! roots. No test inspects the host system, invokes a privileged command or
//! mutates a real installation.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

/// Temporary directory removed when the test ends.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("forge-cli-{label}-{}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temporary directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    fn display(&self) -> String {
        self.path.display().to_string()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn forge(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_forge")).args(args).output().expect("run the forge binary")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn stdout(output: &Output) -> String {
    text(&output.stdout)
}

fn stderr(output: &Output) -> String {
    text(&output.stderr)
}

fn write_definitions(root: &Path) {
    for directory in ["profiles", "components", "presets"] {
        fs::create_dir_all(root.join(directory)).expect("definition directory");
    }
    fs::write(
        root.join("profiles/workstation.toml"),
        "schema_version = 1\nid = \"workstation\"\nname = \"Workstation\"\ncomponents = [\"base\"]\n",
    )
    .expect("profile fixture");
    fs::write(
        root.join("components/base.toml"),
        "schema_version = 1\nid = \"base\"\nname = \"Base\"\ndependencies = []\nconflicts = []\n[desired_state]\npackages = [\"git\"]\n[[desired_state.services]]\nname = \"sshd.service\"\nenabled = true\n",
    )
    .expect("component fixture");
    fs::write(
        root.join("presets/desktop.toml"),
        "schema_version = 1\nid = \"desktop\"\nname = \"Desktop\"\n",
    )
    .expect("preset fixture");
}

/// Target root with OS metadata and an optional pacman local database.
fn write_target(root: &Path, packages: &[(&str, &str)]) {
    fs::create_dir_all(root.join("etc")).expect("target etc");
    fs::write(root.join("etc/os-release"), "ID=arch\nVERSION_ID=rolling\n")
        .expect("os-release fixture");
    let database = root.join("var/lib/pacman/local");
    fs::create_dir_all(&database).expect("pacman database");
    for (name, version) in packages {
        let entry = database.join(format!("{name}-{version}"));
        fs::create_dir_all(&entry).expect("pacman entry");
        fs::write(entry.join("desc"), format!("%NAME%\n{name}\n\n%VERSION%\n{version}\n"))
            .expect("pacman desc fixture");
    }
}

/// Stable recursive snapshot used to prove that a command changed nothing.
fn snapshot(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    fn walk(root: &Path, current: &Path, entries: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
        let mut children: Vec<PathBuf> = fs::read_dir(current)
            .expect("read directory")
            .map(|entry| entry.expect("directory entry").path())
            .collect();
        children.sort();
        for child in children {
            let relative = child.strip_prefix(root).expect("in-root path").to_path_buf();
            let metadata = fs::symlink_metadata(&child).expect("metadata");
            if metadata.is_dir() {
                entries.push((relative, None));
                walk(root, &child, entries);
            } else {
                entries.push((relative, Some(fs::read(&child).expect("file contents"))));
            }
        }
    }

    let mut entries = Vec::new();
    walk(root, root, &mut entries);
    entries
}

#[test]
fn help_lists_every_command() {
    let output = forge(&["--help"]);

    assert!(output.status.success());
    let help = stdout(&output);
    for command in ["validate", "inspect", "plan"] {
        assert!(help.contains(command), "help must mention {command}: {help}");
    }
}

#[test]
fn every_subcommand_has_help() {
    for command in ["validate", "inspect", "plan"] {
        let output = forge(&[command, "--help"]);

        assert!(output.status.success(), "{command}: {}", stderr(&output));
        let help = stdout(&output);
        assert!(help.contains("Usage:"), "{command}: {help}");
        assert!(help.contains("Options:"), "{command}: {help}");
    }
}

#[test]
fn no_subcommand_states_that_nothing_is_performed() {
    let output = forge(&[]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let banner = stdout(&output);
    assert!(banner.contains("read-only command-line interface"), "{banner}");
    assert!(banner.contains("validate, inspect, plan"), "{banner}");
    assert!(banner.contains("No system changes are performed."), "{banner}");
}

#[test]
fn validate_reports_definition_counts() {
    let definitions = TempDir::new("validate-ok");
    write_definitions(definitions.path());

    let output = forge(&["validate", "--definitions", &definitions.display()]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let report = stdout(&output);
    assert!(report.contains("profiles: 1"), "{report}");
    assert!(report.contains("components: 1"), "{report}");
    assert!(report.contains("presets: 1"), "{report}");
    assert!(report.contains("total: 3"), "{report}");
}

#[test]
fn validate_rejects_a_partial_registry() {
    let definitions = TempDir::new("validate-broken");
    write_definitions(definitions.path());
    fs::write(
        definitions.path().join("profiles/workstation.toml"),
        "schema_version = 1\nid = \"workstation\"\nname = \"Workstation\"\ncomponents = [\"missing\"]\n",
    )
    .expect("replace profile fixture");

    let output = forge(&["validate", "--definitions", &definitions.display()]);

    assert_eq!(output.status.code(), Some(1));
    let error = stderr(&output);
    assert!(error.contains("references missing component"), "{error}");
}

#[test]
fn validate_requires_the_definitions_argument() {
    let output = forge(&["validate"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--definitions"));
}

#[test]
fn validate_rejects_a_missing_definition_root() {
    let missing = TempDir::new("validate-missing").join("absent");

    let output = forge(&["validate", "--definitions", &missing.display().to_string()]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("error:"));
}

#[test]
fn inspect_reports_only_requested_observations() {
    let target = TempDir::new("inspect");
    write_target(target.path(), &[("git", "2.47.0-1")]);

    let output = forge(&[
        "inspect",
        "--target-root",
        &target.display(),
        "--package",
        "git",
        "--package",
        "vim",
        "--service",
        "sshd.service",
    ]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let report = stdout(&output);
    assert!(report.contains("id: arch"), "{report}");
    assert!(report.contains("version: rolling"), "{report}");
    assert!(report.contains("git: installed 2.47.0-1"), "{report}");
    assert!(report.contains("vim: not installed"), "{report}");
    assert!(report.contains("sshd.service: enabled unknown, active unknown"), "{report}");
}

#[test]
fn inspect_does_not_invent_an_operating_system() {
    let target = TempDir::new("inspect-empty");

    let output = forge(&["inspect", "--target-root", &target.display()]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("Operating system: unknown"));
}

#[test]
fn inspect_requires_the_target_root_argument() {
    let output = forge(&["inspect"]);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--target-root"));
}

#[test]
fn inspect_rejects_an_unreadable_target_root() {
    let absent = TempDir::new("inspect-absent").join("absent");

    let output = forge(&["inspect", "--target-root", &absent.display().to_string()]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("canonicalize target root"));
}

#[test]
fn inspect_rejects_conflicting_package_selection() {
    let target = TempDir::new("inspect-conflict");
    write_target(target.path(), &[]);

    let output = forge(&[
        "inspect",
        "--target-root",
        &target.display(),
        "--all-packages",
        "--package",
        "git",
    ]);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("cannot be used with"));
}

#[test]
fn inspect_does_not_modify_the_target() {
    let target = TempDir::new("inspect-readonly");
    write_target(target.path(), &[("git", "2.47.0-1")]);
    let before = snapshot(target.path());

    let output = forge(&[
        "inspect",
        "--target-root",
        &target.display(),
        "--package",
        "git",
        "--service",
        "sshd.service",
    ]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(before, snapshot(target.path()));
}

#[test]
fn plan_generates_a_read_only_setup_plan() {
    let definitions = TempDir::new("plan-definitions");
    write_definitions(definitions.path());
    let target = TempDir::new("plan-target");
    write_target(target.path(), &[]);
    let target_before = snapshot(target.path());
    let definitions_before = snapshot(definitions.path());

    let output = forge(&[
        "plan",
        "--definitions",
        &definitions.display(),
        "--target-root",
        &target.display(),
        "--profile",
        "workstation",
        "--plan-id",
        "cli-test",
    ]);

    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let report = stdout(&output);
    assert!(report.contains("Setup plan cli-test"), "{report}");
    assert!(report.contains("install packages: git"), "{report}");
    assert!(report.contains("service-state-unknown"), "{report}");
    assert!(
        report.contains("No changes were applied. This command only generated a read-only plan."),
        "{report}"
    );

    let fingerprint = report
        .lines()
        .find_map(|line| line.trim().strip_prefix("fingerprint: "))
        .expect("plan must print a fingerprint");
    assert_eq!(fingerprint.len(), 64, "{fingerprint}");
    assert!(fingerprint.chars().all(|character| character.is_ascii_hexdigit()));
    assert!(fingerprint.chars().any(|character| character != '0'));

    assert_eq!(target_before, snapshot(target.path()));
    assert_eq!(definitions_before, snapshot(definitions.path()));
}

#[test]
fn plan_rejects_an_unknown_profile() {
    let definitions = TempDir::new("plan-unknown-profile");
    write_definitions(definitions.path());
    let target = TempDir::new("plan-unknown-profile-target");
    write_target(target.path(), &[]);

    let output = forge(&[
        "plan",
        "--definitions",
        &definitions.display(),
        "--target-root",
        &target.display(),
        "--profile",
        "missing",
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("was not found"));
}

#[test]
fn plan_rejects_a_relative_target_root() {
    let definitions = TempDir::new("plan-relative-target");
    write_definitions(definitions.path());

    let output = forge(&[
        "plan",
        "--definitions",
        &definitions.display(),
        "--target-root",
        "relative/root",
        "--profile",
        "workstation",
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("must be absolute"));
}

#[test]
fn plan_requires_a_profile_selection() {
    let definitions = TempDir::new("plan-no-profile");
    write_definitions(definitions.path());
    let target = TempDir::new("plan-no-profile-target");
    write_target(target.path(), &[]);

    let output = forge(&[
        "plan",
        "--definitions",
        &definitions.display(),
        "--target-root",
        &target.display(),
    ]);

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("--profile"));
}

#[test]
fn plan_rejects_missing_definitions() {
    let definitions = TempDir::new("plan-missing-definitions").join("absent");
    let target = TempDir::new("plan-missing-definitions-target");
    write_target(target.path(), &[]);

    let output = forge(&[
        "plan",
        "--definitions",
        &definitions.display().to_string(),
        "--target-root",
        &target.display(),
        "--profile",
        "workstation",
    ]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("error:"));
}
