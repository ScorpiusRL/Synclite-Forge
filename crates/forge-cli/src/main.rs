use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "forge", version, about = "Arch Linux installer and configuration manager")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect the current system (read-only; implementation is pending).
    Inspect,
    /// Validate profile and component definitions (implementation is pending).
    Validate,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    match Cli::parse().command {
        None => {
            println!("Synclite Forge — workspace bootstrap");
            println!("No system changes are performed by this version.");
            println!("Run 'forge --help' to see available commands.");
        }
        Some(Command::Inspect) => {
            println!("System inspection is not implemented yet; no changes were made.");
        }
        Some(Command::Validate) => {
            println!("Definition validation is not implemented yet; no changes were made.");
        }
    }
    Ok(())
}
