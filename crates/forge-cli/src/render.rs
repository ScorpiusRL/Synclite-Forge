//! Human-readable rendering for CLI commands.
//!
//! Rendering is presentation only. It never changes a plan, adds approval or
//! performs an operation.

use forge_core::{
    InstallationPlan, OperationKind, OperationRisk, OperationTarget, PrivilegeRequirement,
    SystemSnapshot,
};

/// Render a read-only Setup plan.
pub fn plan(plan: &InstallationPlan) {
    println!("Setup plan {}", plan.id);
    println!("  fingerprint: {}", plan.fingerprint.as_str());
    println!("  target root: {}", plan.target.target_root().display());
    println!(
        "  selected profiles: {}",
        join(plan.selected_profiles.iter().map(ToString::to_string))
    );
    println!(
        "  selected components: {}",
        join(plan.selected_components.iter().map(ToString::to_string))
    );
    println!("  requires reboot: {}", yes_no(plan.requires_reboot));
    println!();

    if plan.operations.is_empty() {
        println!("Operations: none");
    } else {
        println!("Operations ({}):", plan.operations.len());
        for operation in &plan.operations {
            println!("  - {}", operation.id);
            println!("      summary: {}", operation.summary);
            println!(
                "      component: {}",
                operation.component.as_ref().map_or("(none)".to_owned(), ToString::to_string)
            );
            println!("      action: {}", action(&operation.kind));
            println!("      target: {}", target(&operation.target));
            println!("      risk: {}", risk(operation.risk));
            println!("      privilege: {}", privilege(operation.privilege));
            println!(
                "      depends on: {}",
                join(operation.depends_on.iter().map(ToString::to_string))
            );
        }
    }
    println!();

    if plan.warnings.is_empty() {
        println!("Warnings: none");
    } else {
        println!("Warnings ({}):", plan.warnings.len());
        for warning in &plan.warnings {
            println!("  - [{}] {}", warning.code, warning.message);
        }
    }
    println!();

    if plan.assumptions.is_empty() {
        println!("Assumptions: none");
    } else {
        println!("Assumptions:");
        for assumption in &plan.assumptions {
            println!("  - {}", assumption.description);
        }
    }
    println!();

    println!("No changes were applied. This command only generated a read-only plan.");
}

/// Render a read-only system snapshot.
pub fn snapshot(snapshot: &SystemSnapshot) {
    match &snapshot.os {
        Some(os) => {
            println!("Operating system:");
            println!("  id: {}", or_unknown(os.id.as_deref()));
            println!("  version: {}", or_unknown(os.version.as_deref()));
            println!("  architecture: {}", or_unknown(os.architecture.as_deref()));
        }
        None => println!("Operating system: unknown (no readable os-release found)"),
    }

    if !snapshot.packages.is_empty() {
        println!();
        println!("Packages:");
        for package in &snapshot.packages {
            if package.installed {
                match &package.version {
                    Some(version) => println!("  {}: installed {}", package.name, version),
                    None => println!("  {}: installed (version unknown)", package.name),
                }
            } else {
                println!("  {}: not installed", package.name);
            }
        }
    }

    if !snapshot.services.is_empty() {
        println!();
        println!("Services:");
        for service in &snapshot.services {
            println!(
                "  {}: enabled {}, active {}",
                service.name,
                optional_bool(service.enabled),
                optional_bool(service.active)
            );
        }
    }
}

fn join(values: impl IntoIterator<Item = String>) -> String {
    let values: Vec<String> = values.into_iter().collect();
    if values.is_empty() { "(none)".to_owned() } else { values.join(", ") }
}

fn action(kind: &OperationKind) -> String {
    match kind {
        OperationKind::InstallPackages { packages } => {
            format!("install packages: {}", join(packages.iter().map(ToString::to_string)))
        }
        OperationKind::DeployFile { source, destination, backup_existing } => format!(
            "deploy file {source} -> {destination} (backup existing: {})",
            yes_no(*backup_existing)
        ),
        OperationKind::SetServiceEnabled { service, enabled } => {
            format!("{} service {service}", if *enabled { "enable" } else { "disable" })
        }
    }
}

fn target(target: &OperationTarget) -> String {
    match target {
        OperationTarget::TargetSystem => "system".to_owned(),
        OperationTarget::TargetHome => "target home".to_owned(),
        OperationTarget::LiveEnvironment => "live environment".to_owned(),
        OperationTarget::BlockDevice(identity) => format!("block device {identity}"),
    }
}

fn risk(risk: OperationRisk) -> &'static str {
    match risk {
        OperationRisk::Low => "low",
        OperationRisk::Moderate => "moderate",
        OperationRisk::High => "high",
        OperationRisk::Destructive => "destructive",
    }
}

fn privilege(privilege: PrivilegeRequirement) -> &'static str {
    match privilege {
        PrivilegeRequirement::User => "user",
        PrivilegeRequirement::Elevated => "elevated",
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn or_unknown(value: Option<&str>) -> &str {
    value.unwrap_or("unknown")
}

fn optional_bool(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}
