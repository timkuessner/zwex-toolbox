use std::ffi::OsString;
use std::process::ExitCode;

use toolbox_core::{
    InstallOutcome, ToolboxError, UpdateCheckStatus, UpdateOutcome, UpdateReport, UpdateStatus,
    check_for_update, check_update_by_name, check_updates, install_by_name,
    install_update_from_release, list, remove, run, update_all, update_by_name,
};

use crate::errors;

const REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/timkuessner/zwex-registry/main/registry.json";
const DOWNLOAD_BASE: &str = "https://github.com/timkuessner/zwex-toolbox/releases/latest/download";

pub fn gui() -> ExitCode {
    match toolbox_gui::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn list_tools() -> ExitCode {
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
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn install_tool(name: &str) -> ExitCode {
    println!("Installing {name}...");

    let mut last = None;
    let result = install_by_name(REGISTRY_URL, name, |downloaded, total| {
        show_progress(downloaded, total, &mut last);
    });
    if last.is_some() {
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
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn remove_tool(name: &str) -> ExitCode {
    match remove(name) {
        Ok(()) => {
            println!("Removed {name}.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn run_tool(args: &[OsString]) -> ExitCode {
    let Some((name, args)) = args.split_first() else {
        eprintln!("error: missing package name");
        return ExitCode::FAILURE;
    };

    let Some(name) = name.to_str() else {
        errors::report(&ToolboxError::InvalidName(format!("{name:?}")));
        return ExitCode::FAILURE;
    };

    match run(name, args) {
        Ok(code) => {
            let byte = (code & 0xff) as u8;
            ExitCode::from(if byte == 0 && code != 0 { 1 } else { byte })
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn update(name: Option<&str>, check: bool) -> ExitCode {
    match (name, check) {
        (Some(name), false) => update_one(name),
        (Some(name), true) => update_check_one(name),
        (None, false) => update_all_and_self(),
        (None, true) => update_check_all(),
    }
}

fn update_one(name: &str) -> ExitCode {
    println!("Checking {name}...");

    let mut last = None;
    let result = update_by_name(REGISTRY_URL, name, |downloaded, total| {
        show_progress(downloaded, total, &mut last);
    });
    if last.is_some() {
        eprintln!();
    }

    match result {
        Ok(UpdateOutcome::Updated) => {
            println!("Updated {name}.");
            ExitCode::SUCCESS
        }
        Ok(UpdateOutcome::UpToDate) => {
            println!("{name} is already up to date.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

fn update_check_one(name: &str) -> ExitCode {
    match check_update_by_name(REGISTRY_URL, name) {
        Ok(status) => {
            print_update_check(name, status);
            ExitCode::SUCCESS
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

fn update_check_all() -> ExitCode {
    let mut result = ExitCode::SUCCESS;

    match check_updates(REGISTRY_URL) {
        Ok(checks) if checks.is_empty() => println!("No installed packages."),
        Ok(checks) => {
            for check in checks {
                print_update_check(&check.name, check.status);
            }
        }
        Err(error) => {
            errors::report(&error);
            result = ExitCode::FAILURE;
        }
    }

    if self_update(true) != ExitCode::SUCCESS {
        result = ExitCode::FAILURE;
    }

    result
}

fn update_all_and_self() -> ExitCode {
    let packages = update_all_packages();
    let selbst = self_update(false);

    if packages == ExitCode::SUCCESS && selbst == ExitCode::SUCCESS {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn update_all_packages() -> ExitCode {
    let mut active: Option<String> = None;
    let mut last_percent = None;

    let result = update_all(REGISTRY_URL, |name, downloaded, total| {
        if active.as_deref() != Some(name) {
            if active.is_some() {
                eprintln!();
            }
            active = Some(name.to_owned());
            last_percent = None;
            eprint!("Updating {name}...");
        }

        let Some(percent) = percent(downloaded, total) else {
            return;
        };
        if last_percent != Some(percent) {
            last_percent = Some(percent);
            eprint!("\rUpdating {name}: {percent:>3}%");
        }
    });

    if active.is_some() {
        eprintln!();
    }

    match result {
        Ok(report) => print_update_report(report),
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn self_update(check: bool) -> ExitCode {
    match try_self_update(check) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

fn try_self_update(check: bool) -> Result<(), ToolboxError> {
    match check_for_update(env!("CARGO_PKG_VERSION"), DOWNLOAD_BASE)? {
        UpdateStatus::UpToDate => println!("You're up to date."),
        UpdateStatus::Available(version) => {
            println!("New version available: {version}");
            if check {
                return Ok(());
            }
            println!("Downloading and verifying...");
            install_update_from_release(DOWNLOAD_BASE, env!("CARGO_PKG_VERSION"), &version)?;
            println!("Updated to {version}.");
        }
    }

    Ok(())
}

fn print_update_check(name: &str, status: UpdateCheckStatus) {
    match status {
        UpdateCheckStatus::Available {
            installed_version,
            available_version,
        } => println!("{name}: update available ({installed_version} -> {available_version})"),
        UpdateCheckStatus::UpToDate { version } => {
            println!("{name}: already up to date ({version})");
        }
        UpdateCheckStatus::NotInRegistry { installed_version } => {
            println!("{name}: installed version {installed_version}, but no longer in registry");
        }
    }
}

fn print_update_report(report: UpdateReport) -> ExitCode {
    let empty = report.updated.is_empty()
        && report.up_to_date.is_empty()
        && report.skipped_busy.is_empty()
        && report.not_in_registry.is_empty()
        && report.no_longer_installed.is_empty()
        && report.failed.is_empty();

    if empty {
        println!("No installed tools to update.");
        return ExitCode::SUCCESS;
    }

    print_names("Updated", &report.updated);
    print_names("Already up to date", &report.up_to_date);
    print_names("Skipped (running or busy)", &report.skipped_busy);
    print_names("No longer in the registry", &report.not_in_registry);
    print_names("No longer installed", &report.no_longer_installed);

    for failure in &report.failed {
        eprintln!(
            "error: failed to update {}: {}",
            failure.name, failure.error
        );
        errors::report_chain(&failure.error);
    }

    if report.failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn print_names(label: &str, names: &[String]) {
    if !names.is_empty() {
        println!("{label}: {}", names.join(", "));
    }
}

fn percent(downloaded: u64, total: Option<u64>) -> Option<u32> {
    let total = total.filter(|total| *total > 0)?;
    Some(((u128::from(downloaded) * 100) / u128::from(total)).min(100) as u32)
}

fn show_progress(downloaded: u64, total: Option<u64>, last: &mut Option<u32>) {
    let Some(percent) = percent(downloaded, total) else {
        return;
    };
    if *last != Some(percent) {
        *last = Some(percent);
        eprint!("\r  {percent:>3}%");
    }
}
