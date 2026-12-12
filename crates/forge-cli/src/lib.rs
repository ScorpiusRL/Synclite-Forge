//! Command-line adapter for Synclite Forge.
//!
//! The CLI only parses arguments and renders results. Every use case is
//! delegated to `forge-core`; this crate never reaches into providers, the
//! executor, the shell or privileged system tools.

pub mod render;

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use forge_core::{
    ForgeApplication, InspectionRequest, PackageName, PackageSelection, PlanId, ProfileId,
    ServiceName, SetupPlanRequest, SystemApplication, TargetContext,
};

#[derive(Debug, Parser)]
#[command(name = "forge", version, about = "Arch Linux installer and configuration manager")]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate a directory of profiles, components and presets.
    Validate(ValidateArgs),
    /// Inspect a target system without changing it.
    Inspect(InspectArgs),
    /// Build a read-only Setup plan from selected profiles.
    Plan(PlanArgs),
}

#[derive(Debug, Args)]
struct ValidateArgs {
    /// Directory containing profiles/, components/ and presets/.
    #[arg(long, value_name = "PATH")]
    definitions: PathBuf,
}

#[derive(Debug, Args)]
struct InspectArgs {
    /// Root of the system to inspect; use / for the running system.
    #[arg(long, value_name = "PATH")]
    target_root: PathBuf,
    /// Query every installed package.
    #[arg(long, conflicts_with = "packages")]
    all_packages: bool,
    /// Query a specific package (repeatable).
    #[arg(long = "package", value_name = "NAME")]
    packages: Vec<String>,
    /// Query a specific systemd unit (repeatable).
    #[arg(long = "service", value_name = "UNIT")]
    services: Vec<String>,
}

#[derive(Debug, Args)]
struct PlanArgs {
    /// Directory containing profiles/, components/ and presets/.
    #[arg(long, value_name = "PATH")]
    definitions: PathBuf,
    /// Root of the target system; use / for the running system.
    #[arg(long, value_name = "PATH")]
    target_root: PathBuf,
    /// Profile to apply (repeatable, at least one).
    #[arg(long = "profile", value_name = "ID", required = true)]
    profiles: Vec<String>,
    /// Identifier recorded in the generated plan.
    #[arg(long, value_name = "ID", default_value = "setup")]
    plan_id: String,
}

/// Run one parsed CLI command.
pub fn run(cli: Cli) -> Result<()> {
    match cli.command {
        None => {
            println!("Synclite Forge — read-only command-line interface");
            println!("Commands: validate, inspect, plan");
            println!("Run 'forge --help' for usage. No system changes are performed.");
            Ok(())
        }
        Some(Command::Validate(args)) => validate(args),
        Some(Command::Inspect(args)) => inspect(args),
        Some(Command::Plan(args)) => plan(args),
    }
}

fn validate(args: ValidateArgs) -> Result<()> {
    let application = ForgeApplication::local(&args.definitions)
        .with_context(|| format!("cannot load definitions from {}", args.definitions.display()))?;
    let summary = application.definition_summary();

    println!("Valid definitions in {}:", args.definitions.display());
    println!("  profiles: {}", summary.profiles);
    println!("  components: {}", summary.components);
    println!("  presets: {}", summary.presets);
    println!("  total: {}", summary.total());
    Ok(())
}

fn inspect(args: InspectArgs) -> Result<()> {
    let target = TargetContext::setup(args.target_root.as_path(), None)
        .with_context(|| format!("invalid target root {}", args.target_root.display()))?;
    let request = inspection_request(&args)?;
    let application = SystemApplication::local();
    let snapshot = application.inspect(&target, &request)?;
    render::snapshot(&snapshot);
    Ok(())
}

fn inspection_request(args: &InspectArgs) -> Result<InspectionRequest> {
    let packages = if args.all_packages {
        PackageSelection::All
    } else if args.packages.is_empty() {
        PackageSelection::None
    } else {
        let names = args
            .packages
            .iter()
            .map(|name| PackageName::new(name.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .context("invalid package name")?;
        PackageSelection::Named(names)
    };
    let services = args
        .services
        .iter()
        .map(|name| ServiceName::new(name.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .context("invalid service name")?;

    Ok(InspectionRequest { operating_system: true, packages, services })
}

fn plan(args: PlanArgs) -> Result<()> {
    let target = TargetContext::setup(args.target_root.as_path(), None)
        .with_context(|| format!("invalid target root {}", args.target_root.display()))?;
    let plan_id = PlanId::new(args.plan_id.as_str()).with_context(|| "invalid plan identifier")?;
    let profiles = args
        .profiles
        .iter()
        .map(|profile| ProfileId::new(profile.as_str()))
        .collect::<Result<Vec<_>, _>>()
        .context("invalid profile identifier")?;

    let application = ForgeApplication::local(&args.definitions)
        .with_context(|| format!("cannot load definitions from {}", args.definitions.display()))?;
    let plan = application.create_setup_plan(SetupPlanRequest { plan_id, target, profiles })?;
    render::plan(&plan);
    Ok(())
}
