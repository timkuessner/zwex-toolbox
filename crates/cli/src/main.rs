mod commands;
mod errors;
mod ui;

use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use commands::{install, list, remove, run, search, update};
use std::ffi::OsString;
use std::process::ExitCode;
use toolbox_core::acquire_instance_lock;

#[derive(Debug, Parser)]
#[command(
    name = "zwex",
    version,
    about = "Install, update and run zwex tools",
    after_help = "Run `zwex` without arguments to open the window.\nRun an installed tool with: zwex TOOL [ARGS...]"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ListScope {
    /// Only installed tools.
    Installed,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// List registry tools and 20 community tools (`zwex list installed` for installed tools).
    List {
        #[arg(value_enum)]
        scope: Option<ListScope>,
    },
    /// Search the official registry and community tools.
    Search {
        /// Text to search for in tool names and descriptions.
        query: String,
    },
    /// Install a verified tool (NAME) or a community tool (OWNER/REPO); updates it if already installed.
    Install {
        /// Tool name, OWNER/REPO, or search text with --search.
        package: String,
        /// Search for PACKAGE and choose what to install from the results.
        #[arg(long)]
        search: bool,
    },
    /// Update all installed tools and zwex, one tool, or `self`.
    Update {
        /// Installed tool name, or `self`. Omit to update everything.
        name: Option<String>,
    },
    /// Remove an installed tool (runs its pre-remove hook).
    Remove {
        name: String,
        /// Skip the pre-remove hook and integrity check.
        #[arg(long)]
        force: bool,
    },
    /// Run an installed tool.
    #[command(external_subcommand)]
    External(Vec<OsString>),
}

impl Commands {
    fn needs_exclusive_lock(&self) -> bool {
        matches!(self, Commands::Update { name } if name.as_deref().is_none_or(|name| name == "self"))
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let Some(command) = cli.command else {
        return open_gui();
    };

    let _lock = match acquire_instance_lock(command.needs_exclusive_lock()) {
        Ok(lock) => lock,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };

    match command {
        Commands::List { scope } => list::list(matches!(scope, Some(ListScope::Installed))),
        Commands::Search { query } => search::search(&query),
        Commands::Install {
            package,
            search: true,
        } => install::install_from_search(&package),
        Commands::Install { package, .. } => install::install(&package),
        Commands::Update { name } => update::update(name.as_deref()),
        Commands::Remove { name, force } => remove::remove(&name, force),
        Commands::External(args) => run::run(&args),
    }
}

fn open_gui() -> ExitCode {
    match toolbox_gui::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: could not open the window: {error}");
            eprintln!("hint: the command line still works:\n");
            eprintln!("{}", Cli::command().render_help());
            ExitCode::FAILURE
        }
    }
}
