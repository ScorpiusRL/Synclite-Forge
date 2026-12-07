//! Canonical, infrastructure-independent domain model for Synclite Forge.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Component, Path, PathBuf},
    str::FromStr,
};

use crate::error::DomainError;
use sha2::{Digest, Sha256};

/// Validate a stable machine identifier.
///
/// Identifiers must start and end with an ASCII alphanumeric character so that
/// `.`/`..` and option-like values (`-x`) cannot be represented. Interior
/// characters may use `-`, `_` and `.` for names such as `forge-domain`.
fn validate_identifier(kind: &'static str, value: &str) -> Result<(), DomainError> {
    let invalid = || DomainError::InvalidIdentifier { kind, value: value.to_owned() };

    if value.is_empty() || value.len() > 128 {
        return Err(invalid());
    }

    let bytes = value.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return Err(invalid());
    }
    if !bytes.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(invalid());
    }
    Ok(())
}

macro_rules! string_id {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
                let value = value.into();
                validate_identifier(stringify!($name), &value)?;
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
    /// Validate an Arch Linux package name.
    ///
    /// Arch package names are lowercase and may not start with `-` (which a
    /// process invoker could interpret as an option) or `.`.
    pub fn new(value: impl Into<String>) -> Result<Self, DomainError> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.len() <= 255
            && !value.starts_with('-')
            && !value.starts_with('.')
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'@' | b'+' | b'_' | b'.' | b'-')
            });
        if !valid {
            return Err(DomainError::InvalidValue {
                kind: "package name",
                reason:
                    "expected a non-empty lowercase Arch package name without a leading '-' or '.'"
                        .into(),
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
        let valid = !value.is_empty()
            && value.len() <= 255
            && !value.starts_with('-')
            && !value.contains('/')
            && !value.chars().any(|c| c.is_whitespace() || c.is_control());
        if !valid {
            return Err(DomainError::InvalidValue {
                kind: "service name",
                reason: "expected a non-empty unit name without '/', whitespace, control characters or a leading '-'".into(),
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
        let mut chars = name.chars();
        let valid_first = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        let valid_rest = chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if name.len() > 32 || !valid_first || !valid_rest {
            return Err(DomainError::InvalidValue {
                kind: "target username",
                reason: "expected 1–32 ASCII characters starting with a letter or '_'".into(),
            });
        }
        let home = normalize_absolute_root(home.into(), "target home")?;
        Ok(Self { name, home })
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn home(&self) -> &Path {
        &self.home
    }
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
    pub fn setup(
        target_root: impl Into<PathBuf>,
        user: Option<TargetUser>,
    ) -> Result<Self, DomainError> {
        let target_root = normalize_absolute_root(target_root.into(), "target root")?;
        Ok(Self { mode: ExecutionMode::Setup, target_root, live_root: None, user })
    }

    pub fn full_install(
        target_root: impl Into<PathBuf>,
        live_root: impl Into<PathBuf>,
        user: Option<TargetUser>,
    ) -> Result<Self, DomainError> {
        let target_root = normalize_absolute_root(target_root.into(), "target root")?;
        let live_root = normalize_absolute_root(live_root.into(), "Live root")?;
        if target_root == live_root {
            return Err(DomainError::InvalidTargetContext(
                "Full Install target root and Live root must be distinct".into(),
            ));
        }
        Ok(Self { mode: ExecutionMode::FullInstall, target_root, live_root: Some(live_root), user })
    }

    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }
    pub fn target_root(&self) -> &Path {
        &self.target_root
    }
    pub fn live_root(&self) -> Option<&Path> {
        self.live_root.as_deref()
    }
    pub fn user(&self) -> Option<&TargetUser> {
        self.user.as_ref()
    }
}

/// Validate a lexical absolute root and return its normalized form.
///
/// Rejects relative paths, `..` traversal, a leading `.` component, embedded
/// NUL bytes and non-UTF-8 paths. Interior `./` segments are normalized away
/// by `Path::components`, so the returned path is lexically canonical. The
/// UTF-8 requirement keeps the plan fingerprint canonical: a lossy conversion
/// could otherwise map distinct paths to the same digest.
fn normalize_absolute_root(path: PathBuf, label: &'static str) -> Result<PathBuf, DomainError> {
    let invalid = |reason: String| DomainError::InvalidPath { path: path.clone(), reason };

    if !path.is_absolute() {
        return Err(invalid(format!("{label} must be absolute")));
    }
    let Some(text) = path.to_str() else {
        return Err(invalid(format!("{label} must be valid UTF-8")));
    };
    if text.contains('\0') {
        return Err(invalid(format!("{label} must not contain NUL bytes")));
    }
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Err(invalid(format!(
                    "{label} must not contain parent-directory traversal"
                )));
            }
            Component::CurDir => {
                return Err(invalid(format!("{label} must not contain '.' components")));
            }
            _ => {}
        }
    }

    let mut normalized = PathBuf::new();
    for component in path.components() {
        normalized.push(component.as_os_str());
    }
    Ok(normalized)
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

/// Metadata-only placeholder until the deferred storage/filesystem decisions
/// are accepted (see D-012 and the deferred topics in DECISIONS.md).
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
    source: String,
    destination: String,
}

impl DesiredFile {
    /// Create a managed file request.
    ///
    /// Both paths are relative to declared roots: the component source is
    /// repository-relative and the destination is relative to the target root
    /// or target home selected by the operation.
    pub fn new(
        source: impl Into<String>,
        destination: impl Into<String>,
    ) -> Result<Self, DomainError> {
        let source = source.into();
        let destination = destination.into();
        validate_relative_path("desired file source", &source)?;
        validate_relative_path("desired file destination", &destination)?;
        Ok(Self { source, destination })
    }

    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn destination(&self) -> &str {
        &self.destination
    }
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

/// The scope an operation is allowed to touch inside the plan target context.
///
/// `TargetHome` requires a target user. `LiveEnvironment` and `BlockDevice` are
/// valid only in Full Install. A device identity must be a stable absolute path
/// (for example `/dev/disk/by-id/...`); model/size re-checks and the separate
/// destructive confirmation remain responsibilities of `forge-system` and
/// `forge-core`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum OperationTarget {
    TargetSystem,
    TargetHome,
    LiveEnvironment,
    BlockDevice(String),
}

/// Typed operation payloads.
///
/// Command strings, shell fragments and executable snippets must never be
/// added here; providers receive structured values only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationKind {
    InstallPackages { packages: Vec<PackageName> },
    DeployFile { source: String, destination: String, backup_existing: bool },
    SetServiceEnabled { service: ServiceName, enabled: bool },
}

/// A typed, auditable unit of work.
///
/// Preconditions, verification specifications and retry policy are added with
/// the executor contract; no free-form command field may be introduced.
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

/// Version tag mixed into every plan fingerprint. Change it only with an
/// explicit approval-format migration decision.
const PLAN_FINGERPRINT_VERSION: &str = "synclite-forge-plan-v1";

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

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Calculate a deterministic SHA-256 digest over every approval-relevant
    /// field. Vector order is significant and therefore preserved.
    pub fn calculate(plan: &InstallationPlan) -> Self {
        let mut hash = Sha256::new();
        hash_field(&mut hash, PLAN_FINGERPRINT_VERSION);
        hash_field(&mut hash, plan.id.as_str());
        hash_field(
            &mut hash,
            match plan.mode {
                ExecutionMode::Setup => "setup",
                ExecutionMode::FullInstall => "full-install",
            },
        );
        hash_path(&mut hash, &plan.target.target_root);
        if let Some(live_root) = &plan.target.live_root {
            hash_field(&mut hash, "some-live-root");
            hash_path(&mut hash, live_root);
        } else {
            hash_field(&mut hash, "no-live-root");
        }
        if let Some(user) = &plan.target.user {
            hash_field(&mut hash, "user");
            hash_field(&mut hash, user.name());
            hash_path(&mut hash, user.home());
        } else {
            hash_field(&mut hash, "no-user");
        }
        hash_count(&mut hash, plan.selected_profiles.len());
        for id in &plan.selected_profiles {
            hash_field(&mut hash, id.as_str());
        }
        hash_count(&mut hash, plan.selected_components.len());
        for id in &plan.selected_components {
            hash_field(&mut hash, id.as_str());
        }
        hash_count(&mut hash, plan.operations.len());
        for op in &plan.operations {
            hash_field(&mut hash, op.id.as_str());
            hash_optional(&mut hash, op.component.as_ref().map(ComponentId::as_str));
            hash_field(&mut hash, &op.summary);
            match &op.kind {
                OperationKind::InstallPackages { packages } => {
                    hash_field(&mut hash, "install-packages");
                    hash_count(&mut hash, packages.len());
                    for package in packages {
                        hash_field(&mut hash, package.as_str());
                    }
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
            hash_field(
                &mut hash,
                match op.risk {
                    OperationRisk::Low => "risk-low",
                    OperationRisk::Moderate => "risk-moderate",
                    OperationRisk::High => "risk-high",
                    OperationRisk::Destructive => "risk-destructive",
                },
            );
            hash_field(
                &mut hash,
                match op.privilege {
                    PrivilegeRequirement::User => "privilege-user",
                    PrivilegeRequirement::Elevated => "privilege-elevated",
                },
            );
            hash_count(&mut hash, op.depends_on.len());
            for dependency in &op.depends_on {
                hash_field(&mut hash, dependency.as_str());
            }
        }
        hash_count(&mut hash, plan.warnings.len());
        for warning in &plan.warnings {
            hash_field(&mut hash, &warning.code);
            hash_field(&mut hash, &warning.message);
        }
        hash_count(&mut hash, plan.assumptions.len());
        for assumption in &plan.assumptions {
            hash_field(&mut hash, &assumption.description);
        }
        hash_field(&mut hash, if plan.requires_reboot { "reboot-required" } else { "no-reboot" });
        let digest = hash.finalize();
        let mut hex = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{byte:02x}");
        }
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
        Some(value) => {
            hash_field(hash, "some");
            hash_field(hash, value);
        }
        None => hash_field(hash, "none"),
    }
}

fn hash_path(hash: &mut Sha256, path: &Path) {
    match path.to_str() {
        Some(value) => {
            hash_field(hash, "utf8-path");
            hash_field(hash, value);
        }
        None => {
            // Domain constructors reject non-UTF-8 roots. Keep a distinct tag
            // so a hypothetical bypass cannot silently collide with a UTF-8
            // path of the same lossy representation.
            hash_field(hash, "non-utf8-path");
            hash_field(hash, &path.to_string_lossy());
        }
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
    pub requires_reboot: bool,
    pub fingerprint: PlanFingerprint,
}

impl InstallationPlan {
    /// Check structural plan invariants without mutating anything.
    ///
    /// `forge-core` can call this after constructing a plan so that invalid
    /// plans fail before they are displayed for approval.
    pub fn validate(&self) -> Result<(), DomainError> {
        validate_plan(self)
    }

    /// Replace the stored fingerprint with a digest of the current plan.
    ///
    /// This is only a convenience for the plan-construction layer. Approval
    /// still requires the exact resulting fingerprint and is invalidated by
    /// any later change.
    pub fn recompute_fingerprint(&mut self) {
        self.fingerprint = PlanFingerprint::calculate(self);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserApproval {
    fingerprint: PlanFingerprint,
    confirmed: bool,
}

impl UserApproval {
    /// Record that the user confirmed the exact plan fingerprint.
    ///
    /// This is a trust-boundary constructor: only `forge-core` may call it,
    /// and only after an explicit confirmation. The domain can verify that an
    /// approval matches a fingerprint, but it cannot prove that a human saw
    /// the plan.
    #[must_use]
    pub fn confirm(fingerprint: PlanFingerprint) -> Self {
        Self { fingerprint, confirmed: true }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedPlan {
    plan: InstallationPlan,
}

impl ApprovedPlan {
    /// Bind an approval to a validated plan whose digest matches exactly.
    ///
    /// Structural validation runs first, then the approval binding is checked
    /// against both the stored fingerprint and a digest recomputed from the
    /// complete plan.
    pub fn new(plan: InstallationPlan, approval: UserApproval) -> Result<Self, DomainError> {
        plan.validate()?;
        if !approval.confirmed
            || approval.fingerprint != plan.fingerprint
            || PlanFingerprint::calculate(&plan) != plan.fingerprint
        {
            return Err(DomainError::ApprovalDoesNotMatchPlan);
        }
        Ok(Self { plan })
    }

    pub fn plan(&self) -> &InstallationPlan {
        &self.plan
    }
    pub fn into_plan(self) -> InstallationPlan {
        self.plan
    }
}

fn validate_plan(plan: &InstallationPlan) -> Result<(), DomainError> {
    if plan.mode != plan.target.mode() {
        return Err(DomainError::InvalidTargetContext(
            "plan mode must match its target context".into(),
        ));
    }
    validate_unique_ids("selected profile", plan.selected_profiles.iter().map(ProfileId::as_str))?;
    validate_unique_ids(
        "selected component",
        plan.selected_components.iter().map(ComponentId::as_str),
    )?;

    let mut indices = BTreeMap::new();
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
        validate_operation_kind(operation)?;
        validate_operation_target(plan, operation)?;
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

fn validate_unique_ids<'a>(
    kind: &'static str,
    ids: impl Iterator<Item = &'a str>,
) -> Result<(), DomainError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(DomainError::InvalidValue {
                kind,
                reason: format!("duplicate identifier {id:?}"),
            });
        }
    }
    Ok(())
}

fn validate_operation_kind(operation: &Operation) -> Result<(), DomainError> {
    match &operation.kind {
        OperationKind::InstallPackages { packages } => {
            if packages.is_empty() {
                return Err(DomainError::InvalidValue {
                    kind: "operation packages",
                    reason: format!("operation {} must install at least one package", operation.id),
                });
            }
            validate_unique_ids("operation package", packages.iter().map(PackageName::as_str))?;
        }
        OperationKind::DeployFile { source, destination, .. } => {
            validate_relative_path("deployment source", source)?;
            validate_relative_path("deployment destination", destination)?;
        }
        OperationKind::SetServiceEnabled { .. } => {}
    }
    Ok(())
}

fn validate_operation_target(
    plan: &InstallationPlan,
    operation: &Operation,
) -> Result<(), DomainError> {
    match &operation.target {
        OperationTarget::TargetSystem => {}
        OperationTarget::TargetHome => {
            if plan.target.user().is_none() {
                return Err(DomainError::InvalidTargetContext(format!(
                    "operation {} targets the target home but the plan has no target user",
                    operation.id
                )));
            }
        }
        OperationTarget::LiveEnvironment => {
            if plan.mode != ExecutionMode::FullInstall {
                return Err(DomainError::InvalidTargetContext(
                    "Setup operations cannot target the Live environment".into(),
                ));
            }
        }
        OperationTarget::BlockDevice(identity) => {
            if plan.mode != ExecutionMode::FullInstall {
                return Err(DomainError::InvalidTargetContext(
                    "Setup operations cannot target block devices".into(),
                ));
            }
            validate_block_device(identity)?;
            if operation.risk != OperationRisk::Destructive {
                return Err(DomainError::InvalidValue {
                    kind: "block device operation risk",
                    reason: format!("operation {} must be classified as Destructive", operation.id),
                });
            }
        }
    }
    Ok(())
}

fn validate_relative_path(kind: &'static str, value: &str) -> Result<(), DomainError> {
    let invalid = |reason: String| DomainError::InvalidValue { kind, reason };
    if value.is_empty() {
        return Err(invalid("must not be empty".into()));
    }
    if value.contains('\0') {
        return Err(invalid("must not contain NUL bytes".into()));
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(invalid("must be relative to the declared target root".into()));
    }
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Err(invalid("must not contain parent-directory traversal".into()));
            }
            Component::CurDir => {
                return Err(invalid("must not contain '.' components".into()));
            }
            _ => {}
        }
    }
    Ok(())
}

fn validate_block_device(identity: &str) -> Result<(), DomainError> {
    if identity.is_empty() {
        return Err(DomainError::InvalidValue {
            kind: "block device identity",
            reason: "must not be empty".into(),
        });
    }
    if identity.chars().any(char::is_control) {
        return Err(DomainError::InvalidValue {
            kind: "block device identity",
            reason: "must not contain control characters".into(),
        });
    }
    let path = Path::new(identity);
    if !path.is_absolute() {
        return Err(DomainError::InvalidValue {
            kind: "block device identity",
            reason: "must be an absolute device path".into(),
        });
    }
    normalize_absolute_root(path.to_path_buf(), "block device identity")?;
    Ok(())
}

/// Lifecycle state of one typed operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationStatus {
    Pending,
    Running,
    Succeeded,
    Skipped,
    Failed,
    RequiresReboot,
    NeedsUserAction,
}

/// Outcome of post-operation verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerificationOutcome {
    Satisfied,
    Unsatisfied,
    Unknown,
}

/// Verification of the state produced by one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationResult {
    pub operation_id: OperationId,
    pub outcome: VerificationOutcome,
    pub details: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationResult {
    pub operation_id: OperationId,
    pub status: OperationStatus,
    pub verification: Option<VerificationResult>,
    pub message: Option<String>,
}

/// Canonical report for one execution attempt.
///
/// The fingerprint binds the report to the exact approved plan. Persistent
/// storage DTOs belong to `forge-executor`; this type stays format-independent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    pub run_id: RunId,
    pub plan_id: PlanId,
    pub plan_fingerprint: PlanFingerprint,
    pub results: Vec<OperationResult>,
    pub reboot_required: bool,
    pub completed: bool,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;

    fn user() -> TargetUser {
        TargetUser::new("alice", "/home/alice").expect("valid target user")
    }

    fn setup_plan() -> InstallationPlan {
        let target = TargetContext::setup("/mnt/test", Some(user())).expect("valid target");
        plan_with(target, ExecutionMode::Setup)
    }

    fn full_install_plan() -> InstallationPlan {
        let target = TargetContext::full_install("/mnt/arch", "/", Some(user()))
            .expect("valid full install target");
        plan_with(target, ExecutionMode::FullInstall)
    }

    fn plan_with(target: TargetContext, mode: ExecutionMode) -> InstallationPlan {
        let install = Operation {
            id: OperationId::new("install-vim").expect("valid id"),
            component: Some(ComponentId::new("base").expect("valid id")),
            summary: "Install vim".into(),
            kind: OperationKind::InstallPackages {
                packages: vec![
                    PackageName::new("vim").expect("valid package"),
                    PackageName::new("git").expect("valid package"),
                ],
            },
            target: OperationTarget::TargetSystem,
            risk: OperationRisk::Low,
            privilege: PrivilegeRequirement::Elevated,
            depends_on: vec![],
        };
        let deploy = Operation {
            id: OperationId::new("deploy-config").expect("valid id"),
            component: Some(ComponentId::new("base").expect("valid id")),
            summary: "Deploy configuration".into(),
            kind: OperationKind::DeployFile {
                source: "files/config".into(),
                destination: ".config/app".into(),
                backup_existing: true,
            },
            target: OperationTarget::TargetHome,
            risk: OperationRisk::Low,
            privilege: PrivilegeRequirement::User,
            depends_on: vec![install.id.clone()],
        };
        let service = Operation {
            id: OperationId::new("enable-service").expect("valid id"),
            component: None,
            summary: "Enable service".into(),
            kind: OperationKind::SetServiceEnabled {
                service: ServiceName::new("app.service").expect("valid service"),
                enabled: true,
            },
            target: OperationTarget::TargetSystem,
            risk: OperationRisk::Low,
            privilege: PrivilegeRequirement::Elevated,
            depends_on: vec![deploy.id.clone()],
        };
        let mut plan = InstallationPlan {
            id: PlanId::new("plan-1").expect("valid id"),
            mode,
            target,
            selected_profiles: vec![ProfileId::new("desktop").expect("valid id")],
            selected_components: vec![ComponentId::new("base").expect("valid id")],
            operations: vec![install, deploy, service],
            warnings: vec![PlanWarning { code: "W-1".into(), message: "warning".into() }],
            assumptions: vec![PlanAssumption { description: "assumption".into() }],
            requires_reboot: false,
            fingerprint: PlanFingerprint::from_sha256_hex("0".repeat(64))
                .expect("valid placeholder fingerprint"),
        };
        plan.recompute_fingerprint();
        plan
    }

    fn approval_for(plan: &InstallationPlan) -> UserApproval {
        UserApproval::confirm(plan.fingerprint.clone())
    }

    fn assert_fingerprint_changes(mutate: impl FnOnce(&mut InstallationPlan)) {
        let original = setup_plan();
        let mut changed = original.clone();
        mutate(&mut changed);
        assert_ne!(
            PlanFingerprint::calculate(&original),
            PlanFingerprint::calculate(&changed),
            "fingerprint must cover the mutated field"
        );
    }

    #[test]
    fn identifiers_accept_stable_machine_names() {
        let id = ProfileId::new("desktop-main").expect("valid id");
        assert_eq!(id.as_str(), "desktop-main");
        assert_eq!(id.to_string(), "desktop-main");
        assert_eq!("desktop-main".parse::<ProfileId>(), Ok(id));

        assert!(ComponentId::new("a").is_ok());
        assert!(ComponentId::new("A1_b.c").is_ok());
        assert!(PresetId::new("uefi-btrfs").is_ok());
        assert!(OperationId::new("install-base").is_ok());
        assert!(PlanId::new("plan.1").is_ok());
        assert!(RunId::new("run_1").is_ok());
    }

    #[test]
    fn identifiers_reject_empty_oversized_and_unsafe_values() {
        for value in ["", " ", "a/b", "-a", "a-", ".", "..", "a b", "a\0b", "é"] {
            assert!(ProfileId::new(value).is_err(), "should reject {value:?}");
        }
        assert!(ProfileId::new("a".repeat(129)).is_err());
        assert_eq!(
            ProfileId::new("").expect_err("empty id"),
            DomainError::InvalidIdentifier { kind: "ProfileId", value: String::new() }
        );
        assert_eq!(
            ComponentId::new("../escape").expect_err("unsafe id"),
            DomainError::InvalidIdentifier { kind: "ComponentId", value: "../escape".into() }
        );
    }

    #[test]
    fn package_names_follow_arch_rules() {
        for value in ["", "Vim", "-vim", ".vim", "vim/extra", "vim extra", "vim\0"] {
            assert!(PackageName::new(value).is_err(), "should reject {value:?}");
        }
        assert!(PackageName::new("a".repeat(256)).is_err());
        assert_eq!(PackageName::new("gcc-libs").expect("valid package").as_str(), "gcc-libs");
        assert!(PackageName::new("lib32-glibc").is_ok());
        assert!(PackageName::new("python-pyqt6").is_ok());
        assert!(PackageName::new("ttf-nerd-fonts-symbols").is_ok());
    }

    #[test]
    fn service_names_reject_commands_and_control_characters() {
        for value in ["", "-foo", "foo/bar", "foo bar", "foo\nbar", "foo\u{1}bar"] {
            assert!(ServiceName::new(value).is_err(), "should reject {value:?}");
        }
        assert!(ServiceName::new("a".repeat(256)).is_err());
        assert!(ServiceName::new("NetworkManager.service").is_ok());
        assert!(ServiceName::new("getty@tty1.service").is_ok());
    }

    #[test]
    fn target_user_validates_name_and_home() {
        for name in ["", " ", "-alice", "1alice", "al ice", "alice/", "ü"] {
            assert!(
                TargetUser::new(name, "/home/alice").is_err(),
                "should reject username {name:?}"
            );
        }
        assert!(TargetUser::new("a".repeat(33), "/home/a").is_err());
        assert!(TargetUser::new("alice", "relative").is_err());
        assert!(TargetUser::new("alice", "/home/../etc").is_err());
        assert!(TargetUser::new("alice", "/home/\0alice").is_err());

        let normalized = TargetUser::new("alice", "/home/./alice").expect("normalized home");
        assert_eq!(normalized.home(), Path::new("/home/alice"));

        let user = TargetUser::new("alice_1", "/home/alice/").expect("valid user");
        assert_eq!(user.name(), "alice_1");
        assert_eq!(user.home(), Path::new("/home/alice"));
    }

    #[test]
    fn target_contexts_validate_mode_and_roots() {
        assert!(TargetContext::setup("relative", None).is_err());
        assert!(TargetContext::setup("/mnt/../etc", None).is_err());
        assert!(TargetContext::setup("/mnt/\0arch", None).is_err());

        let normalized = TargetContext::setup("/mnt/./arch", None).expect("normalized root");
        assert_eq!(normalized.target_root(), Path::new("/mnt/arch"));

        let setup = TargetContext::setup("/mnt/arch/", None).expect("valid setup target");
        assert_eq!(setup.mode(), ExecutionMode::Setup);
        assert_eq!(setup.target_root(), Path::new("/mnt/arch"));
        assert!(setup.live_root().is_none());
        assert!(setup.user().is_none());

        assert!(TargetContext::full_install("/mnt/arch", "/mnt/arch", None).is_err());
        assert!(TargetContext::full_install("/mnt/arch", "relative", None).is_err());
        let full = TargetContext::full_install("/mnt/arch", "/", None).expect("valid full target");
        assert_eq!(full.mode(), ExecutionMode::FullInstall);
        assert_eq!(full.live_root(), Some(Path::new("/")));
    }

    #[cfg(unix)]
    #[test]
    fn target_roots_must_be_utf8() {
        use std::os::unix::ffi::OsStringExt;

        let path = PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', 0xff]));
        assert!(TargetContext::setup(path, None).is_err());
    }

    #[test]
    fn constructed_plan_is_valid() {
        let plan = setup_plan();
        assert_eq!(plan.validate(), Ok(()));
        let approved =
            ApprovedPlan::new(plan.clone(), approval_for(&plan)).expect("valid approval");
        assert_eq!(approved.plan(), &plan);
    }

    #[test]
    fn plan_mode_must_match_target_context() {
        let mut plan = setup_plan();
        plan.target = TargetContext::full_install("/mnt/arch", "/", None).expect("valid target");
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidTargetContext(_))));
    }

    #[test]
    fn duplicate_operation_ids_are_rejected() {
        let mut plan = setup_plan();
        let duplicate = plan.operations[0].clone();
        plan.operations.push(duplicate);
        plan.recompute_fingerprint();
        assert_eq!(plan.validate(), Err(DomainError::DuplicateOperationId("install-vim".into())));
    }

    #[test]
    fn operation_summary_must_not_be_blank() {
        let mut plan = setup_plan();
        plan.operations[0].summary = "  \t".into();
        plan.recompute_fingerprint();
        assert!(matches!(
            plan.validate(),
            Err(DomainError::InvalidValue { kind: "operation summary", .. })
        ));
    }

    #[test]
    fn dependencies_must_reference_earlier_operations() {
        let mut plan = setup_plan();
        plan.operations[0].depends_on = vec![OperationId::new("missing").expect("valid id")];
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidOperationDependency { .. })));

        let mut plan = setup_plan();
        plan.operations[0].depends_on = vec![plan.operations[2].id.clone()];
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidOperationDependency { .. })));

        let mut plan = setup_plan();
        plan.operations[1].depends_on = vec![plan.operations[1].id.clone()];
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidOperationDependency { .. })));
    }

    #[test]
    fn operation_dependency_cycles_are_impossible_to_approve() {
        let mut plan = setup_plan();
        plan.operations[0].depends_on = vec![plan.operations[2].id.clone()];
        plan.operations[2].depends_on = vec![plan.operations[0].id.clone()];
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidOperationDependency { .. })));
    }

    #[test]
    fn selected_definitions_must_not_be_duplicated() {
        let mut plan = setup_plan();
        plan.selected_profiles.push(plan.selected_profiles[0].clone());
        plan.recompute_fingerprint();
        assert!(matches!(
            plan.validate(),
            Err(DomainError::InvalidValue { kind: "selected profile", .. })
        ));

        let mut plan = setup_plan();
        plan.selected_components.push(plan.selected_components[0].clone());
        plan.recompute_fingerprint();
        assert!(matches!(
            plan.validate(),
            Err(DomainError::InvalidValue { kind: "selected component", .. })
        ));
    }

    #[test]
    fn package_operations_require_unique_non_empty_lists() {
        let mut plan = setup_plan();
        plan.operations[0].kind = OperationKind::InstallPackages { packages: vec![] };
        plan.recompute_fingerprint();
        assert!(matches!(
            plan.validate(),
            Err(DomainError::InvalidValue { kind: "operation packages", .. })
        ));

        let mut plan = setup_plan();
        let vim = PackageName::new("vim").expect("valid package");
        plan.operations[0].kind =
            OperationKind::InstallPackages { packages: vec![vim.clone(), vim] };
        plan.recompute_fingerprint();
        assert!(matches!(
            plan.validate(),
            Err(DomainError::InvalidValue { kind: "operation package", .. })
        ));
    }

    #[test]
    fn deployment_paths_must_be_relative_and_contained() {
        let cases = [
            ("", "files/destination", "deployment source"),
            ("/etc/source", "files/destination", "deployment source"),
            ("../source", "files/destination", "deployment source"),
            ("dir/../source", "files/destination", "deployment source"),
            (".", "files/destination", "deployment source"),
            ("files/source", "", "deployment destination"),
            ("files/source", "/etc/destination", "deployment destination"),
            ("files/source", "../destination", "deployment destination"),
        ];

        for (source, destination, kind) in cases {
            let mut plan = setup_plan();
            plan.operations[1].kind = OperationKind::DeployFile {
                source: source.into(),
                destination: destination.into(),
                backup_existing: true,
            };
            plan.recompute_fingerprint();
            let error = plan.validate().expect_err("path should be rejected");
            assert!(
                matches!(error, DomainError::InvalidValue { kind: actual, .. } if actual == kind),
                "unexpected error for {source:?} -> {destination:?}: {error:?}"
            );
        }

        let mut plan = setup_plan();
        plan.operations[1].kind = OperationKind::DeployFile {
            source: "files//config".into(),
            destination: "dir/./config".into(),
            backup_existing: true,
        };
        plan.recompute_fingerprint();
        assert_eq!(plan.validate(), Ok(()));
    }

    #[test]
    fn desired_files_validate_relative_paths() {
        let file = DesiredFile::new("files/config", ".config/app").expect("valid file");
        assert_eq!(file.source(), "files/config");
        assert_eq!(file.destination(), ".config/app");

        assert!(DesiredFile::new("/etc/source", ".config/app").is_err());
        assert!(DesiredFile::new("files/config", "../app").is_err());
    }

    #[test]
    fn target_home_operations_require_a_target_user() {
        let mut plan = setup_plan();
        plan.target = TargetContext::setup("/mnt/test", None).expect("valid target");
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidTargetContext(_))));
    }

    #[test]
    fn setup_cannot_target_live_environment_or_block_devices() {
        let mut plan = setup_plan();
        plan.operations[0].target = OperationTarget::LiveEnvironment;
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidTargetContext(_))));

        let mut plan = setup_plan();
        plan.operations[0].target = OperationTarget::BlockDevice("/dev/disk/by-id/ata-test".into());
        plan.operations[0].risk = OperationRisk::Destructive;
        plan.recompute_fingerprint();
        assert!(matches!(plan.validate(), Err(DomainError::InvalidTargetContext(_))));
    }

    #[test]
    fn full_install_block_device_operations_require_destructive_risk() {
        let mut plan = full_install_plan();
        plan.operations[0].target = OperationTarget::BlockDevice("/dev/disk/by-id/ata-test".into());
        plan.operations[0].risk = OperationRisk::Low;
        plan.recompute_fingerprint();
        assert!(matches!(
            plan.validate(),
            Err(DomainError::InvalidValue { kind: "block device operation risk", .. })
        ));

        plan.operations[0].risk = OperationRisk::Destructive;
        plan.recompute_fingerprint();
        assert_eq!(plan.validate(), Ok(()));
    }

    #[test]
    fn block_device_identity_must_be_an_absolute_contained_path() {
        for identity in ["", "sda", "relative/device", "/dev/../sda", "/dev/\0sda"] {
            let mut plan = full_install_plan();
            plan.operations[0].target = OperationTarget::BlockDevice(identity.into());
            plan.operations[0].risk = OperationRisk::Destructive;
            plan.recompute_fingerprint();
            assert!(plan.validate().is_err(), "should reject block device identity {identity:?}");
        }
    }

    #[test]
    fn approved_plan_requires_the_exact_plan_fingerprint() {
        let plan = setup_plan();
        let wrong = PlanFingerprint::from_sha256_hex("b".repeat(64)).expect("valid hash");
        assert_eq!(
            ApprovedPlan::new(plan.clone(), UserApproval::confirm(wrong)),
            Err(DomainError::ApprovalDoesNotMatchPlan)
        );
    }

    #[test]
    fn approval_is_invalidated_by_any_plan_change() {
        let mut plan = setup_plan();
        let approval = approval_for(&plan);
        plan.operations[1].summary = "changed after approval".into();
        assert_eq!(ApprovedPlan::new(plan, approval), Err(DomainError::ApprovalDoesNotMatchPlan));
    }

    #[test]
    fn structural_validation_runs_before_fingerprint_verification() {
        let mut plan = setup_plan();
        plan.operations.push(plan.operations[0].clone());
        let approval = approval_for(&plan);
        assert_eq!(
            ApprovedPlan::new(plan, approval),
            Err(DomainError::DuplicateOperationId("install-vim".into()))
        );
    }

    #[test]
    fn fingerprint_is_stable_and_recomputation_is_explicit() {
        let plan = setup_plan();
        let first = PlanFingerprint::calculate(&plan);
        let second = PlanFingerprint::calculate(&plan);
        assert_eq!(first, second);
        assert_eq!(first, plan.fingerprint);

        let mut plan = plan;
        plan.requires_reboot = true;
        assert_ne!(PlanFingerprint::calculate(&plan), plan.fingerprint);
        plan.recompute_fingerprint();
        assert_eq!(PlanFingerprint::calculate(&plan), plan.fingerprint);
    }

    #[test]
    fn fingerprint_covers_plan_identity_and_selection() {
        assert_fingerprint_changes(|plan| {
            plan.id = PlanId::new("plan-2").expect("valid id");
        });
        assert_fingerprint_changes(|plan| {
            plan.mode = ExecutionMode::FullInstall;
        });
        assert_fingerprint_changes(|plan| {
            plan.selected_profiles.push(ProfileId::new("extra").expect("valid id"));
        });
        assert_fingerprint_changes(|plan| {
            plan.selected_components.push(ComponentId::new("extra").expect("valid id"));
        });
    }

    #[test]
    fn fingerprint_covers_target_and_user() {
        assert_fingerprint_changes(|plan| {
            plan.target = TargetContext::setup("/mnt/other", Some(user())).expect("valid target");
        });
        assert_fingerprint_changes(|plan| {
            plan.target = TargetContext::setup(
                "/mnt/test",
                Some(TargetUser::new("bob", "/home/bob").expect("valid user")),
            )
            .expect("valid target");
        });
        assert_fingerprint_changes(|plan| {
            plan.target = TargetContext::setup(
                "/mnt/test",
                Some(TargetUser::new("alice", "/home/other").expect("valid user")),
            )
            .expect("valid target");
        });
        assert_fingerprint_changes(|plan| {
            plan.target = TargetContext::setup("/mnt/test", None).expect("valid target");
        });

        let original = full_install_plan();
        let mut changed = original.clone();
        changed.target = TargetContext::full_install("/mnt/arch", "/run/archiso", Some(user()))
            .expect("valid target");
        assert_ne!(PlanFingerprint::calculate(&original), PlanFingerprint::calculate(&changed));
    }

    #[test]
    fn fingerprint_covers_every_operation_field() {
        assert_fingerprint_changes(|plan| {
            plan.operations[0].id = OperationId::new("install-vim-2").expect("valid id");
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].component = None;
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].summary = "Install a different package".into();
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::InstallPackages { packages } = &mut plan.operations[0].kind {
                packages[0] = PackageName::new("neovim").expect("valid package");
            } else {
                panic!("test plan must install packages");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::InstallPackages { packages } = &mut plan.operations[0].kind {
                packages.swap(0, 1);
            } else {
                panic!("test plan must install packages");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::InstallPackages { packages } = &mut plan.operations[0].kind {
                packages.push(PackageName::new("curl").expect("valid package"));
            } else {
                panic!("test plan must install packages");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::DeployFile { source, .. } = &mut plan.operations[1].kind {
                *source = "files/other".into();
            } else {
                panic!("test plan must deploy files");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::DeployFile { destination, .. } = &mut plan.operations[1].kind {
                *destination = ".config/other".into();
            } else {
                panic!("test plan must deploy files");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::DeployFile { backup_existing, .. } = &mut plan.operations[1].kind
            {
                *backup_existing = false;
            } else {
                panic!("test plan must deploy files");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::SetServiceEnabled { service, .. } = &mut plan.operations[2].kind {
                *service = ServiceName::new("other.service").expect("valid service");
            } else {
                panic!("test plan must manage services");
            }
        });
        assert_fingerprint_changes(|plan| {
            if let OperationKind::SetServiceEnabled { enabled, .. } = &mut plan.operations[2].kind {
                *enabled = false;
            } else {
                panic!("test plan must manage services");
            }
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].target = OperationTarget::TargetHome;
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].target = OperationTarget::LiveEnvironment;
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].target =
                OperationTarget::BlockDevice("/dev/disk/by-id/ata-test".into());
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].risk = OperationRisk::High;
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[0].privilege = PrivilegeRequirement::User;
        });
        assert_fingerprint_changes(|plan| {
            plan.operations[2].depends_on.clear();
        });
        assert_fingerprint_changes(|plan| {
            plan.operations.pop();
        });

        let mut first = full_install_plan();
        first.operations[0].target = OperationTarget::BlockDevice("/dev/disk/by-id/ata-a".into());
        first.operations[0].risk = OperationRisk::Destructive;
        let mut second = first.clone();
        second.operations[0].target = OperationTarget::BlockDevice("/dev/disk/by-id/ata-b".into());
        assert_ne!(PlanFingerprint::calculate(&first), PlanFingerprint::calculate(&second));
    }

    #[test]
    fn fingerprint_covers_warnings_assumptions_and_reboot_requirement() {
        assert_fingerprint_changes(|plan| {
            plan.warnings[0].code = "W-2".into();
        });
        assert_fingerprint_changes(|plan| {
            plan.warnings[0].message = "different warning".into();
        });
        assert_fingerprint_changes(|plan| {
            plan.warnings
                .push(PlanWarning { code: "W-2".into(), message: "second warning".into() });
        });
        assert_fingerprint_changes(|plan| {
            plan.assumptions[0].description = "different assumption".into();
        });
        assert_fingerprint_changes(|plan| {
            plan.assumptions.push(PlanAssumption { description: "second assumption".into() });
        });
        assert_fingerprint_changes(|plan| {
            plan.requires_reboot = true;
        });
    }

    #[test]
    fn fingerprint_encoding_is_unambiguous_across_fields() {
        let mut split_warning = setup_plan();
        split_warning.warnings = vec![PlanWarning { code: "ab".into(), message: String::new() }];
        let mut joined_warning = setup_plan();
        joined_warning.warnings = vec![PlanWarning { code: "a".into(), message: "b".into() }];
        assert_ne!(
            PlanFingerprint::calculate(&split_warning),
            PlanFingerprint::calculate(&joined_warning)
        );

        let mut split_profiles = setup_plan();
        split_profiles.selected_profiles =
            vec![ProfileId::new("a").expect("valid id"), ProfileId::new("bc").expect("valid id")];
        let mut joined_profiles = setup_plan();
        joined_profiles.selected_profiles =
            vec![ProfileId::new("ab").expect("valid id"), ProfileId::new("c").expect("valid id")];
        assert_ne!(
            PlanFingerprint::calculate(&split_profiles),
            PlanFingerprint::calculate(&joined_profiles)
        );
    }

    #[test]
    fn fingerprint_hex_is_validated_and_normalized() {
        assert!(PlanFingerprint::from_sha256_hex("abc").is_err());
        assert!(PlanFingerprint::from_sha256_hex("g".repeat(64)).is_err());

        let uppercase = PlanFingerprint::from_sha256_hex("A".repeat(64)).expect("valid hash");
        assert_eq!(uppercase.as_str(), "a".repeat(64));
    }
}
