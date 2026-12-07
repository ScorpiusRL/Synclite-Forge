//! Canonical, infrastructure-independent domain model for Synclite Forge.

use std::{
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};

use crate::error::DomainError;
use sha2::{Digest, Sha256};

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
    /// This canonical encoding is part of the domain approval contract.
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

    /// Calculate a deterministic SHA-256 digest over every approval-relevant
    /// field. Vector order is significant and therefore preserved.
    pub fn calculate(plan: &InstallationPlan) -> Self {
        let mut hash = Sha256::new();
        hash_field(&mut hash, "synclite-forge-plan-v1");
        hash_field(&mut hash, plan.id.as_str());
        hash_field(&mut hash, match plan.mode {
            ExecutionMode::Setup => "setup",
            ExecutionMode::FullInstall => "full-install",
        });
        hash_field(&mut hash, &plan.target.target_root.to_string_lossy());
        if let Some(live_root) = &plan.target.live_root {
            hash_field(&mut hash, "some-live-root");
            hash_field(&mut hash, &live_root.to_string_lossy());
        } else {
            hash_field(&mut hash, "no-live-root");
        }
        if let Some(user) = &plan.target.user {
            hash_field(&mut hash, "user");
            hash_field(&mut hash, user.name());
            hash_field(&mut hash, &user.home().to_string_lossy());
        } else {
            hash_field(&mut hash, "no-user");
        }
        hash_count(&mut hash, plan.selected_profiles.len());
        for id in &plan.selected_profiles { hash_field(&mut hash, id.as_str()); }
        hash_count(&mut hash, plan.selected_components.len());
        for id in &plan.selected_components { hash_field(&mut hash, id.as_str()); }
        hash_count(&mut hash, plan.operations.len());
        for op in &plan.operations {
            hash_field(&mut hash, op.id.as_str());
            hash_optional(&mut hash, op.component.as_ref().map(ComponentId::as_str));
            hash_field(&mut hash, &op.summary);
            match &op.kind {
                OperationKind::InstallPackages { packages } => {
                    hash_field(&mut hash, "install-packages");
                    hash_count(&mut hash, packages.len());
                    for package in packages { hash_field(&mut hash, package.as_str()); }
                }
                OperationKind::DeployFile { source, destination, backup_existing } => {
                    hash_field(&mut hash, "deploy-file");
                    hash_field(&mut hash, source);
                    hash_field(&mut hash, destination);
                    hash_field(&mut hash, if *backup_existing { "backup" } else { "no-backup" });
                }
                OperationKind::SetServiceEnabled { service, enabled } => {
                    hash_field(&mut hash, "set-service-enabled");
                    hash_field(&mut hash, service.as_str());
                    hash_field(&mut hash, if *enabled { "enabled" } else { "disabled" });
                }
            }
            match &op.target {
                OperationTarget::TargetSystem => hash_field(&mut hash, "target-system"),
                OperationTarget::TargetHome => hash_field(&mut hash, "target-home"),
                OperationTarget::LiveEnvironment => hash_field(&mut hash, "live-environment"),
                OperationTarget::BlockDevice(identity) => {
                    hash_field(&mut hash, "block-device");
                    hash_field(&mut hash, identity);
                }
            }
            hash_field(&mut hash, match op.risk {
                OperationRisk::Low => "risk-low",
                OperationRisk::Moderate => "risk-moderate",
                OperationRisk::High => "risk-high",
                OperationRisk::Destructive => "risk-destructive",
            });
            hash_field(&mut hash, match op.privilege {
                PrivilegeRequirement::User => "privilege-user",
                PrivilegeRequirement::Elevated => "privilege-elevated",
            });
            hash_count(&mut hash, op.depends_on.len());
            for dependency in &op.depends_on { hash_field(&mut hash, dependency.as_str()); }
        }
        hash_count(&mut hash, plan.warnings.len());
        for warning in &plan.warnings {
            hash_field(&mut hash, &warning.code);
            hash_field(&mut hash, &warning.message);
        }
        hash_count(&mut hash, plan.assumptions.len());
        for assumption in &plan.assumptions { hash_field(&mut hash, &assumption.description); }
        let digest = hash.finalize();
        let mut hex = String::with_capacity(64);
        for byte in digest { use std::fmt::Write as _; let _ = write!(&mut hex, "{byte:02x}"); }
        Self(hex)
    }
}

fn hash_field(hash: &mut Sha256, value: &str) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value.as_bytes());
}

fn hash_count(hash: &mut Sha256, count: usize) {
    hash.update((count as u64).to_be_bytes());
}

fn hash_optional(hash: &mut Sha256, value: Option<&str>) {
    match value {
        Some(value) => { hash_field(hash, "some"); hash_field(hash, value); }
        None => hash_field(hash, "none"),
    }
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
        if !approval.confirmed\n            || approval.fingerprint != plan.fingerprint\n            || PlanFingerprint::calculate(&plan) != plan.fingerprint\n        {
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
    let mut indices = std::collections::BTreeMap::new();
    for (index, operation) in plan.operations.iter().enumerate() {
        if indices.insert(operation.id.clone(), index).is_some() {
            return Err(DomainError::DuplicateOperationId(operation.id.to_string()));
        }
        if operation.summary.trim().is_empty() {
            return Err(DomainError::InvalidValue {
                kind: "operation summary",
                reason: "must not be empty".into(),
            });
        }
        if matches!(&operation.target, OperationTarget::LiveEnvironment)
            && plan.mode != ExecutionMode::FullInstall
        {
            return Err(DomainError::InvalidTargetContext(
                "Setup operations cannot target the Live environment".into(),
            ));
        }
        if matches!(&operation.target, OperationTarget::BlockDevice(_))
            && plan.mode != ExecutionMode::FullInstall
        {
            return Err(DomainError::InvalidTargetContext(
                "Setup operations cannot target block devices".into(),
            ));
        }
    }
    for (index, operation) in plan.operations.iter().enumerate() {
        for dependency in &operation.depends_on {
            if indices.get(dependency).is_none_or(|dependency_index| *dependency_index >= index) {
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


#[cfg(test)]
mod tests {
    use super::*;

    fn test_plan() -> InstallationPlan {
        let target = TargetContext::setup("/mnt/test", None).expect("valid target");
        let mut plan = InstallationPlan {
            id: PlanId::new("plan-1").expect("valid id"),
            mode: ExecutionMode::Setup,
            target,
            selected_profiles: vec![],
            selected_components: vec![],
            operations: vec![Operation {
                id: OperationId::new("install-base").expect("valid id"),
                component: None,
                summary: "Install a package".into(),
                kind: OperationKind::InstallPackages {
                    packages: vec![PackageName::new("vim").expect("valid package")],
                },
                target: OperationTarget::TargetSystem,
                risk: OperationRisk::Low,
                privilege: PrivilegeRequirement::Elevated,
                depends_on: vec![],
            }],
            warnings: vec![],
            assumptions: vec![],
            fingerprint: PlanFingerprint::from_sha256_hex("a".repeat(64)).expect("valid hash"),
        };
        plan.fingerprint = PlanFingerprint::calculate(&plan);
        plan
    }

    #[test]
    fn identifiers_reject_path_and_whitespace_characters() {
        assert!(ProfileId::new("desktop/profile").is_err());
        assert!(ComponentId::new("two words").is_err());
        assert!(ProfileId::new("desktop-main").is_ok());
    }

    #[test]
    fn setup_target_requires_absolute_root_and_has_no_live_root() {
        assert!(TargetContext::setup("relative", None).is_err());
        let target = TargetContext::setup("/mnt/system", None).expect("valid target");
        assert_eq!(target.mode(), ExecutionMode::Setup);
        assert!(target.live_root().is_none());
    }

    #[test]
    fn full_install_requires_distinct_absolute_roots() {
        assert!(TargetContext::full_install("/mnt/arch", "/mnt/arch", None).is_err());
        let target = TargetContext::full_install("/mnt/arch", "/", None).expect("valid roots");
        assert_eq!(target.live_root(), Some(Path::new("/")));
    }

    #[test]
    fn approval_is_bound_to_exact_plan_fingerprint() {
        let plan = test_plan();
        let wrong = PlanFingerprint::from_sha256_hex("b".repeat(64)).expect("valid hash");
        assert_eq!(
            ApprovedPlan::new(plan.clone(), UserApproval::confirm(wrong)),
            Err(DomainError::ApprovalDoesNotMatchPlan)
        );
        let approval = UserApproval::confirm(plan.fingerprint.clone());
        assert!(ApprovedPlan::new(plan, approval).is_ok());
    }

    #[test]
    fn setup_plan_cannot_target_live_environment_or_block_device() {
        let mut plan = test_plan();
        plan.operations[0].target = OperationTarget::LiveEnvironment;
        plan.fingerprint = PlanFingerprint::calculate(&plan);
        assert!(ApprovedPlan::new(
            plan.clone(),
            UserApproval::confirm(plan.fingerprint.clone())
        ).is_err());

        plan.operations[0].target = OperationTarget::BlockDevice("/dev/sda".into());
        plan.fingerprint = PlanFingerprint::calculate(&plan);
        assert!(ApprovedPlan::new(
            plan.clone(),
            UserApproval::confirm(plan.fingerprint.clone())
        ).is_err());
    }

    #[test]
    fn plan_rejects_duplicate_operation_ids_and_unknown_dependencies() {
        let mut plan = test_plan();
        let mut second = plan.operations[0].clone();
        second.id = OperationId::new("install-extra").expect("valid id");
        second.depends_on.push(OperationId::new("missing").expect("valid id"));
        plan.operations.push(second);
        plan.fingerprint = PlanFingerprint::calculate(&plan);
        assert!(ApprovedPlan::new(
            plan.clone(),
            UserApproval::confirm(plan.fingerprint.clone())
        ).is_err());
    }

    #[test]
    fn duplicate_operation_ids_are_rejected() {
        let mut plan = test_plan();
        let duplicate = plan.operations[0].clone();
        plan.operations.push(duplicate);
        plan.fingerprint = PlanFingerprint::calculate(&plan);
        assert!(ApprovedPlan::new(
            plan.clone(),
            UserApproval::confirm(plan.fingerprint.clone())
        ).is_err());
    }

    #[test]
    fn fingerprint_requires_sha256_hex() {
        assert!(PlanFingerprint::from_sha256_hex("abc").is_err());
        assert!(PlanFingerprint::from_sha256_hex("g".repeat(64)).is_err());
    }
}


#[cfg(test)]
mod fingerprint_integrity_tests {
    use super::*;

    #[test]
    fn changing_approval_relevant_plan_data_invalidates_approval() {
        let target = TargetContext::setup("/mnt/test", None).expect("valid target");
        let mut plan = InstallationPlan {
            id: PlanId::new("integrity-plan").expect("valid id"),
            mode: ExecutionMode::Setup,
            target,
            selected_profiles: vec![],
            selected_components: vec![],
            operations: vec![],
            warnings: vec![],
            assumptions: vec![],
            fingerprint: PlanFingerprint::from_sha256_hex("0".repeat(64)).expect("valid hash"),
        };
        plan.fingerprint = PlanFingerprint::calculate(&plan);
        let approval = UserApproval::confirm(plan.fingerprint.clone());
        plan.warnings.push(PlanWarning {
            code: "new-warning".into(),
            message: "Plan changed after approval".into(),
        });
        assert_eq!(
            ApprovedPlan::new(plan, approval),
            Err(DomainError::ApprovalDoesNotMatchPlan)
        );
    }
}
