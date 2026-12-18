mod commands;
mod errors;
mod ui;

use std::ffi::OsString;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use toolbox_core::acquire_instance_lock;

use commands::{info, install, list, maintenance, search, tool, update};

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

    /// Install a package, or search and pick packages with --search.
    Install {
        /// Official package name, community OWNER/REPO reference, or search text with --search.
        package: String,
        /// Treat PACKAGE as search text and choose what to install from the results.
        #[arg(long)]
        search: bool,
        /// With --search: also search unverified community packages.
        #[arg(long, requires = "search")]
        community: bool,
        /// Required for unverified community packages (skips the prompt with --search).
        #[arg(long)]
        allow_unverified: bool,
    },

    /// Update installed packages (official and community) and zwex itself.
    Update {
        /// Name of the installed package, or `self` for zwex itself. Omit to update everything.
        name: Option<String>,
        /// Check for updates without installing them.
        #[arg(long)]
        check: bool,
    },

    /// Remove an installed package.
    Remove { name: String },

    /// Verify installed package files against their recorded SHA-256 metadata.
    Verify { name: Option<String> },

    /// Remove stale temporary files and expired registry cache files.
    Clean,

    /// Diagnose store, platform, and official-registry availability.
    Doctor,

    /// Execute an installed tool directly.
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

impl Commands {
    fn needs_exclusive_lock(&self) -> bool {
        match self {
            Commands::Clean => true,
            Commands::Update { name, check: false } => name.as_deref().is_none_or(|n| n == "self"),
            _ => false,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let exclusive = cli
        .command
        .as_ref()
        .is_some_and(Commands::needs_exclusive_lock);

    let _lock = match acquire_instance_lock(exclusive) {
        Ok(lock) => lock,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };

    match cli.command {
        Some(Commands::List) => list::list_tools(),
        Some(Commands::Search { query, community }) => search::search_packages(&query, community),
        Some(Commands::Info { package }) => info::package_info(&package),
        Some(Commands::Sync) => maintenance::sync_registry(),
        Some(Commands::Install {
            package,
            search: true,
            community,
            allow_unverified,
        }) => install::install_from_search(&package, community, allow_unverified),
        Some(Commands::Install {
            package,
            allow_unverified,
            ..
        }) => install::install_reference(&package, allow_unverified),
        Some(Commands::Update { name, check }) => update::update(name.as_deref(), check),
        Some(Commands::Remove { name }) => tool::remove_tool(&name),
        Some(Commands::Verify { name }) => maintenance::verify(name.as_deref()),
        Some(Commands::Clean) => maintenance::clean(),
        Some(Commands::Doctor) => maintenance::doctor(),
        Some(Commands::External(args)) => tool::run_tool(&args),
        None => commands::gui(),
    }
}
