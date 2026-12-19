use std::process::ExitCode;

use toolbox_core::{ToolUpdateStatus, check_updates};

use super::self_update::self_update;
use super::{REGISTRY_URL, exit_code, install};
use crate::errors;

pub fn update(name: Option<&str>) -> ExitCode {
    match name {
        Some("self") => self_update(false),
        Some(name) => update_tools(Some(name)),
        None => {
            let tools = update_tools(None);
            let zwex = self_update(false);
            exit_code(tools == ExitCode::SUCCESS && zwex == ExitCode::SUCCESS)
        }
    }
}

fn update_tools(name: Option<&str>) -> ExitCode {
    let checks = match check_updates(REGISTRY_URL, name) {
        Ok(checks) => checks,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };
    if checks.is_empty() {
        println!("No tools installed.");
        return ExitCode::SUCCESS;
    }

    let mut ok = true;
    for check in checks {
        match check.status {
            ToolUpdateStatus::UpToDate => {
                println!("{}: up to date ({})", check.name, check.installed_version)
            }
            ToolUpdateStatus::NotInRegistry => {
                println!(
                    "{}: {} installed, no longer in the registry",
                    check.name, check.installed_version
                );
            }
            ToolUpdateStatus::Failed(error) => {
                eprintln!("error: could not check {} for updates:", check.name);
                errors::report(&error);
                ok = false;
            }
            ToolUpdateStatus::Available(package) => ok &= install::install_resolved(&package),
        }
    }
    exit_code(ok)
}
