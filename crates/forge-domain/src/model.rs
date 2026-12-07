//! Canonical, infrastructure-independent domain model for Synclite Forge.

use std::{
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};

use crate::error::DomainError;

macro_rules! string_id {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
                let value = value.into();
                if value.is_empty()
                    || value.len() > 128
                    || !value
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
                {
                    return Err(DomainError::InvalidIdentifier {
                        kind: stringify!($name),
                        value,
                    });
                }
                Ok(Self(value))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = DomainError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::new(value)
            }
        }
    };
}

string_id!(ProfileId);
string_id!(ComponentId);
string_id!(PresetId);
string_id!(OperationId);
string_id!(PlanId);
string_id!(RunId);

/// Stable package identifier accepted by the supported package provider.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageName(String);

impl PackageName {
    pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 255
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'@' | b'+' | b'_' | b'.' | b'-'))
        {
            return Err(DomainError::InvalidValue {
                kind: "package name",
                reason: "expected a non-empty package identifier".into(),
            });
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A systemd unit name, not a command or service-manager invocation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServiceName(String);

impl ServiceName {
    pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 255
            || value.starts_with('-')
            || value.contains('/')
            || value.chars().any(char::is_whitespace)
        {
            return Err(DomainError::InvalidValue {
                kind: "service name",
                reason: "expected a non-empty unit name".into(),
            });
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServiceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExecutionMode {
    Setup,
    FullInstall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetUser {
    name: String,
    home: PathBuf,
}

impl TargetUser {
    pub fn new(name: impl Into<String>, home: impl Into<PathBuf>) -> Result<Self, DomainError> {
        let name = name.into();
        let home = home.into();
        if name.is_empty()
            || name.len() > 32
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(DomainError::InvalidValue {
                kind: "target username",
                reason: "expected 1–32 ASCII letters, digits, '_' or '-'".into(),
            });
        }
        if !home.is_absolute() {
            return Err(DomainError::InvalidPath {
                path: home,
                reason: "target home must be absolute".into(),
            });
        }
        Ok(Self { name, home })
    }

    pub fn name(&self) -> &str { &self.name }
    pub fn home(&self) -> &Path { &self.home }
}

/// Explicit roots for the environment being inspected or modified.
///
/// This type validates lexical properties only. Symlink resolution and
/// containment checks must be repeated by forge-system immediately before I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetContext {
    mode: ExecutionMode,
    target_root: PathBuf,
    live_root: Option<PathBuf>,
    user: Option<TargetUser>,
}

impl TargetContext {
    pub fn setup(target_root: impl Into<PathBuf>, user: Option<TargetUser>) -> Result<Self, DomainError> {
        let target_root = target_root.into();
        validate_absolute_root(&target_root, "target root")?;
        Ok(Self { mode: ExecutionMode::Setup, target_root, live_root: None, user })
    }

    pub fn full_install(
        target_root: impl Into<PathBuf>,
        live_root: impl Into<PathBuf>,
        user: Option<TargetUser>,
    ) -> Result<Self, DomainError> {
        let target_root = target_root.into();
        let live_root = live_root.into();
        validate_absolute_root(&target_root, "target root")?;
        validate_absolute_root(&live_root, "Live root")?;
        if target_root == live_root {
            return Err(DomainError::InvalidTargetContext(
                "Full Install target root and Live root must be distinct".into(),
            ));
        }
        Ok(Self { mode: ExecutionMode::FullInstall, target_root, live_root: Some(live_root), user })
    }

    pub fn mode(&self) -> ExecutionMode { self.mode }
    pub fn target_root(&self) -> &Path { &self.target_root }
    pub fn live_root(&self) -> Option<&Path> { self.live_root.as_deref() }
    pub fn user(&self) -> Option<&TargetUser> { self.user.as_ref() }
}

fn validate_absolute_root(path: &Path, label: &'static str) -> Result<(), DomainError> {
    if !path.is_absolute() {
        return Err(DomainError::InvalidPath {
            path: path.to_path_buf(),
            reason: format!("{label} must be absolute"),
        });
    }
    if path.components().any(|part| matches!(part, std::path::Component::ParentDir)) {
        return Err(DomainError::InvalidPath {
            path: path.to_path_buf(),
            reason: format!("{label} must not contain parent-directory traversal"),
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    pub description: Option<String>,
    pub components: Vec<ComponentId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentDefinition {
    pub id: ComponentId,
    pub name: String,
    pub description: Option<String>,
    pub dependencies: Vec<ComponentId>,
    pub conflicts: Vec<ComponentId>,
    pub desired_state: DesiredState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationPreset {
    pub id: PresetId,
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DesiredState {
    pub packages: Vec<PackageName>,
    pub files: Vec<DesiredFile>,
    pub services: Vec<DesiredService>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredFile {
    pub source: String,
    pub destination: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredService {
    pub name: ServiceName,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SystemSnapshot {
    pub os: Option<OperatingSystemInfo>,
    pub packages: Vec<PackageObservation>,
    pub services: Vec<ServiceObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatingSystemInfo {
    pub id: Option<String>,
    pub version: Option<String>,
    pub architecture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageObservation {
    pub name: PackageName,
    pub installed: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceObservation {
    pub name: ServiceName,
    pub enabled: Option<bool>,
    pub active: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OperationRisk {
    Low,
    Moderate,
    High,
    Destructive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrivilegeRequirement {
    User,
    Elevated,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OperationTarget {
    TargetSystem,
    TargetHome,
    LiveEnvironment,
    BlockDevice(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationKind {
    InstallPackages { packages: Vec<PackageName> },
    DeployFile { source: String, destination: String, backup_existing: bool },
    SetServiceEnabled { service: ServiceName, enabled: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: OperationId,
    pub component: Option<ComponentId>,
    pub summary: String,
    pub kind: OperationKind,
    pub target: OperationTarget,
    pub risk: OperationRisk,
    pub privilege: PrivilegeRequirement,
    pub depends_on: Vec<OperationId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanWarning {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanAssumption {
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanFingerprint(String);

impl PlanFingerprint {
    /// Construct from a lowercase or uppercase hexadecimal SHA-256 digest.
    /// Digest calculation and canonical plan encoding belong to forge-core.
    pub fn from_sha256_hex(value: impl Into<String>) -> Result<Self, DomainError> {
        let value = value.into();
        if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(DomainError::InvalidValue {
                kind: "plan fingerprint",
                reason: "expected exactly 64 hexadecimal characters (SHA-256)".into(),
            });
        }
        Ok(Self(value.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str { &self.0 }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallationPlan {
    pub id: PlanId,
    pub mode: ExecutionMode,
    pub target: TargetContext,
    pub selected_profiles: Vec<ProfileId>,
    pub selected_components: Vec<ComponentId>,
    pub operations: Vec<Operation>,
    pub warnings: Vec<PlanWarning>,
    pub assumptions: Vec<PlanAssumption>,
    pub fingerprint: PlanFingerprint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserApproval {
    fingerprint: PlanFingerprint,
    confirmed: bool,
}

impl UserApproval {
    /// Called by the application layer only after an explicit user confirmation.
    pub fn confirm(fingerprint: PlanFingerprint) -> Self {
        Self { fingerprint, confirmed: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedPlan {
    plan: InstallationPlan,
}

impl ApprovedPlan {
    pub fn new(plan: InstallationPlan, approval: UserApproval) -> Result<Self, DomainError> {
        if !approval.confirmed || approval.fingerprint != plan.fingerprint {
            return Err(DomainError::ApprovalDoesNotMatchPlan);
        }
        validate_plan(&plan)?;
        Ok(Self { plan })
    }

    pub fn plan(&self) -> &InstallationPlan { &self.plan }
    pub fn into_plan(self) -> InstallationPlan { self.plan }
}

fn validate_plan(plan: &InstallationPlan) -> Result<(), DomainError> {
    if plan.mode != plan.target.mode() {
        return Err(DomainError::InvalidTargetContext(
            "plan mode must match its target context".into(),
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for operation in &plan.operations {
        if !ids.insert(&operation.id) {
            return Err(DomainError::DuplicateOperationId(operation.id.to_string()));
        }
        if operation.summary.trim().is_empty() {
            return Err(DomainError::InvalidValue {
                kind: "operation summary",
                reason: "must not be empty".into(),
            });
        }
        if matches!(operation.target, OperationTarget::LiveEnvironment)
            && plan.mode != ExecutionMode::FullInstall
        {
            return Err(DomainError::InvalidTargetContext(
                "Setup operations cannot target the Live environment".into(),
            ));
        }
        if matches!(operation.target, OperationTarget::BlockDevice(_))
            && plan.mode != ExecutionMode::FullInstall
        {
            return Err(DomainError::InvalidTargetContext(
                "Setup operations cannot target block devices".into(),
            ));
        }
    }
    for operation in &plan.operations {
        for dependency in &operation.depends_on {
            if !ids.contains(dependency) || dependency == &operation.id {
                return Err(DomainError::InvalidOperationDependency {
                    operation: operation.id.to_string(),
                    dependency: dependency.to_string(),
                });
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationStatus {
    Pending,
    Running,
    Succeeded,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationResult {
    pub operation_id: OperationId,
    pub status: OperationStatus,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub run_id: RunId,
    pub plan_id: PlanId,
    pub results: Vec<OperationResult>,
    pub completed: bool,
}
