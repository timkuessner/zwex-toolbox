mod commands;
mod errors;

use std::ffi::OsString;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use toolbox_core::acquire_instance_lock;

#[derive(Debug, Parser)]
#[command(name = "zwex", version, about = "Manage and run zwex tools")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// List tools available in the official registry.
    List,

    /// Search official packages. Add --community to search unverified GitHub packages.
    Search {
        /// Text to search for in package names and descriptions.
        query: String,
        /// Include repositories tagged with the zwex-tool-unverified GitHub topic.
        #[arg(long)]
        community: bool,
    },

    /// Show package metadata and trust/source information.
    Info {
        /// Official package name or community OWNER/REPO reference.
        package: String,
    },

    /// Refresh the signed official registry cache.
    Sync,

    /// Install an official package or an explicitly opted-in community package.
    Install {
        /// Official package name or community OWNER/REPO reference.
        package: String,
        /// Required for every unverified community package installation.
        #[arg(long)]
        allow_unverified: bool,
    },

    /// Update installed packages and zwex itself.
    Update {
        /// Name of the installed package, or `self` for zwex itself. Omit to update everything.
        name: Option<String>,

        /// Check for updates without installing them.
        #[arg(long)]
        check: bool,
    },

    /// Remove an installed package.
    Remove {
        /// Name of the tool to remove.
        name: String,
    },

    /// Verify installed package files against their recorded SHA-256 metadata.
    Verify {
        /// Optional installed package name. Omit to verify all installed packages.
        name: Option<String>,
    },

    /// Remove stale temporary files and expired registry cache files.
    Clean,

    /// Diagnose store, platform, and official-registry availability.
    Doctor,

    /// Execute an installed tool directly.
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let exclusive = matches!(
        &cli.command,
        Some(Commands::Update {
            name: None,
            check: false
        })
    ) || matches!(&cli.command, Some(Commands::Clean))
        || matches!(
            &cli.command,
            Some(Commands::Update { name: Some(name), check: false }) if name == "self"
        );

    let _lock = match acquire_instance_lock(exclusive) {
        Ok(lock) => lock,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };

    match cli.command {
        Some(Commands::List) => commands::list_tools(),
        Some(Commands::Search { query, community }) => commands::search_packages(&query, community),
        Some(Commands::Info { package }) => commands::package_info(&package),
        Some(Commands::Sync) => commands::sync_registry(),
        Some(Commands::Install {
            package,
            allow_unverified,
        }) => commands::install_tool(&package, allow_unverified),
        Some(Commands::Update { name, check }) => commands::update(name.as_deref(), check),
        Some(Commands::Remove { name }) => commands::remove_tool(&name),
        Some(Commands::Verify { name }) => commands::verify(&name),
        Some(Commands::Clean) => commands::clean(),
        Some(Commands::Doctor) => commands::doctor(),
        Some(Commands::External(args)) => commands::run_tool(&args),
        None => commands::gui(),
    }
}
