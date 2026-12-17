use std::error::Error;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use toolbox_core::{
    InstallOutcome, ToolboxError, UpdateStatus, check_for_update, install_by_name,
    install_update_from_release, list, remove, run,
};

const REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/timkuessner/zwex-registry/main/registry.json";
const DOWNLOAD_BASE: &str = "https://github.com/timkuessner/zwex-toolbox/releases/latest/download";

#[derive(Debug, Parser)]
#[command(name = "zwex", version, about = "Manage and run zwex tools")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Update zwex-toolbox to the latest release.
    SelfUpdate {
        /// Check for an update without installing it.
        #[arg(long)]
        check: bool,
    },

    /// List tools available in the registry.
    List,

    /// Install a tool from the registry.
    Install {
        /// Name of the tool to install.
        name: String,
    },

    /// Run an installed tool.
    Run {
        /// Name of the installed tool.
        name: String,
        /// Arguments passed directly to the tool.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    /// Remove an installed tool.
    Remove {
        /// Name of the tool to remove.
        name: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::SelfUpdate { check }) => run_self_update(check),
        Some(Commands::List) => run_list(),
        Some(Commands::Install { name }) => run_install(&name),
        Some(Commands::Run { name, args }) => run_tool(&name, &args),
        Some(Commands::Remove { name }) => run_remove(&name),
        None => {
            println!("Welcome to zwex-toolbox");
            println!("Use --help to see available commands.");
            ExitCode::SUCCESS
        }
    }
}

fn run_self_update(check_only: bool) -> ExitCode {
    match try_self_update(check_only) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report_error(&error);
            ExitCode::FAILURE
        }
    }
}

fn try_self_update(check_only: bool) -> Result<(), ToolboxError> {
    match check_for_update(env!("CARGO_PKG_VERSION"), DOWNLOAD_BASE)? {
        UpdateStatus::UpToDate => {
            println!("You're up to date.");
        }
        UpdateStatus::Available(version) => {
            println!("New version available: {version}");
            if check_only {
                return Ok(());
            }

            println!("Downloading and verifying...");
            install_update_from_release(DOWNLOAD_BASE, env!("CARGO_PKG_VERSION"), &version)?;
            println!("Updated to {version}.");
        }
    }

    Ok(())
}

fn run_list() -> ExitCode {
    match list(REGISTRY_URL) {
        Ok(tools) if tools.is_empty() => {
            println!("No tools in the registry.");
            ExitCode::SUCCESS
        }
        Ok(tools) => {
            println!(
                "{:<16} {:<10} {:<10} DESCRIPTION",
                "NAME", "LATEST", "INSTALLED"
            );

            for tool in tools {
                let installed = tool.installed_version.as_deref().unwrap_or("-");
                println!(
                    "{:<16} {:<10} {:<10} {}",
                    tool.name, tool.available_version, installed, tool.description
                );
            }

            ExitCode::SUCCESS
        }
        Err(error) => {
            report_error(&error);
            ExitCode::FAILURE
        }
    }
}

fn run_install(name: &str) -> ExitCode {
    println!("Installing {name}...");

    let mut last_percent = None;
    let progress = |downloaded: u64, total: Option<u64>| {
        let Some(total) = total.filter(|total| *total > 0) else {
            return;
        };

        let percent = ((u128::from(downloaded) * 100) / u128::from(total)).min(100) as u32;
        if last_percent != Some(percent) {
            last_percent = Some(percent);
            eprint!("\r  {percent:>3}%");
        }
    };

    let result = install_by_name(REGISTRY_URL, name, progress);
    if last_percent.is_some() {
        eprintln!();
    }

    match result {
        Ok(InstallOutcome::Installed) => {
            println!("Installed {name}.");
            ExitCode::SUCCESS
        }
        Ok(InstallOutcome::AlreadyInstalled) => {
            println!("{name} is already installed.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            report_error(&error);
            ExitCode::FAILURE
        }
    }
}

fn run_tool(name: &str, args: &[String]) -> ExitCode {
    match run(name, args) {
        Ok(code) => {
            let byte = (code & 0xff) as u8;
            ExitCode::from(if byte == 0 && code != 0 { 1 } else { byte })
        }
        Err(error) => {
            report_error(&error);
            ExitCode::FAILURE
        }
    }
}

fn run_remove(name: &str) -> ExitCode {
    match remove(name) {
        Ok(()) => {
            println!("Removed {name}.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            report_error(&error);
            ExitCode::FAILURE
        }
    }
}

fn print_error_chain(error: &(dyn Error + 'static)) {
    let mut cause = error.source();
    while let Some(source) = cause {
        eprintln!("  caused by: {source}");
        cause = source.source();
    }
}

fn report_error(error: &ToolboxError) {
    eprintln!("error: {error}");
    print_error_chain(error);

    match error {
        ToolboxError::Network(_) | ToolboxError::DownloadInterrupted(_) => {
            eprintln!("hint: check your internet connection and try again.");
        }
        ToolboxError::Http(status) if status.as_u16() == 404 => {
            eprintln!("hint: the requested registry or release asset was not found.");
        }
        ToolboxError::ChecksumMismatch { .. } => {
            eprintln!(
                "hint: the download did not match its published SHA-256 checksum and was discarded."
            );
        }
        ToolboxError::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            eprintln!(
                "hint: check permissions on the zwex-toolbox data directory and executable location."
            );
        }
        ToolboxError::InvalidName(_) => {
            eprintln!("hint: tool names may contain lowercase letters, digits and hyphens only.");
        }
        ToolboxError::UnknownTool(name) => {
            eprintln!("hint: run `zwex list` to see available tools. {name:?} is not listed.");
        }
        ToolboxError::NotInstalled(name) => {
            eprintln!("hint: run `zwex install {name}` first.");
        }
        ToolboxError::UnsupportedPlatform { name, platform } => {
            eprintln!("hint: {name} has no build for {platform}.");
        }
        ToolboxError::BadRegistry => {
            eprintln!("hint: check the registry JSON and its schema-1 entries.");
        }
        ToolboxError::InvalidChecksum => {
            eprintln!("hint: the published checksum must be a 64-character SHA-256 hex digest.");
        }
        ToolboxError::DownloadTooLarge { .. } => {
            eprintln!("hint: the server sent more data than allowed; the download was discarded.");
        }
        ToolboxError::BadInstalled => {
            eprintln!(
                "hint: delete installed.json in the zwex-toolbox data directory and reinstall your tools."
            );
        }
        ToolboxError::UnsupportedSchema(_) => {
            eprintln!("hint: this zwex is too old for the published data; run `zwex self-update`.");
        }
        ToolboxError::Signature(_) => {
            eprintln!(
                "hint: the metadata signature did not verify. If a release was just published, wait a few minutes and retry."
            );
        }
        ToolboxError::SmokeTest(_) => {
            eprintln!("hint: the downloaded update did not run correctly and was not installed.");
        }
        ToolboxError::UpdateNotNewer => {
            eprintln!("hint: run `zwex self-update --check` to see the latest version.");
        }
        ToolboxError::RolledBack(_) => {
            eprintln!("hint: the previous executable was restored; the update was not kept.");
        }
        ToolboxError::RollbackFailed { backup } => {
            eprintln!("hint: restore the executable manually from {backup:?}.");
        }
        _ => {}
    }
}
