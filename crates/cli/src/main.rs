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
    /// List tools available in the registry.
    List,

    /// Install a tool from the registry.
    Install {
        /// Name of the tool to install.
        name: String,
    },

    /// Update installed packages and zwex itself.
    Update {
        /// Name of the installed package, or `self` for zwex itself. Omit to update everything.
        name: Option<String>,

        /// Check for updates without installing them.
        #[arg(long)]
        check: bool,
    },

    /// Remove an installed tool.
    Remove {
        /// Name of the tool to remove.
        name: String,
    },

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
    ) || matches!(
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
        Some(Commands::Install { name }) => commands::install_tool(&name),
        Some(Commands::Update { name, check }) => commands::update(name.as_deref(), check),
        Some(Commands::Remove { name }) => commands::remove_tool(&name),
        Some(Commands::External(args)) => commands::run_tool(&args),
        None => commands::gui(),
    }
}
