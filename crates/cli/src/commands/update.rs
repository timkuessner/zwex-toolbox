use std::process::ExitCode;

use toolbox_core::{
    UpdateCheckStatus, UpdateOutcome, UpdateReport, check_update_by_name, check_updates,
    update_all, update_by_name,
};

use super::self_update::self_update;
use super::{REGISTRY_URL, exit_code, finish};
use crate::errors;
use crate::ui::progress::{MultiProgress, ProgressLine};

pub fn update(name: Option<&str>, check: bool) -> ExitCode {
    match (name, check) {
        (Some("self"), check) => self_update(check),
        (Some(name), false) => update_one(name),
        (Some(name), true) => check_one(name),
        (None, false) => both(update_everything(), self_update(false)),
        (None, true) => both(check_everything(), self_update(true)),
    }
}

fn update_one(name: &str) -> ExitCode {
    println!("Checking {name}...");
    let mut progress = ProgressLine::new(format!("Updating {name}..."));
    let result = update_by_name(REGISTRY_URL, name, |downloaded, total| {
        progress.update(downloaded, total)
    });
    progress.finish();

    finish(result, |outcome| {
        match outcome {
            UpdateOutcome::Updated => println!("Updated {name}."),
            UpdateOutcome::UpToDate => println!("{name} is already up to date."),
        }
        ExitCode::SUCCESS
    })
}

fn check_one(name: &str) -> ExitCode {
    finish(check_update_by_name(REGISTRY_URL, name), |status| {
        exit_code(print_check(name, &status))
    })
}

fn check_everything() -> ExitCode {
    finish(check_updates(REGISTRY_URL), |checks| {
        if checks.is_empty() {
            println!("No installed packages.");
        }
        let mut ok = true;
        for check in &checks {
            ok &= print_check(&check.name, &check.status);
        }
        exit_code(ok)
    })
}

fn update_everything() -> ExitCode {
    let mut progress = MultiProgress::default();
    let result = update_all(REGISTRY_URL, |name, downloaded, total| {
        progress.update(name, downloaded, total)
    });
    drop(progress);
    finish(result, print_report)
}

fn print_check(name: &str, status: &UpdateCheckStatus) -> bool {
    match status {
        UpdateCheckStatus::Available {
            installed_version,
            available_version,
        } => {
            println!("{name}: update available ({installed_version} -> {available_version})");
        }
        UpdateCheckStatus::UpToDate { version } => println!("{name}: up to date ({version})"),
        UpdateCheckStatus::NotInRegistry { installed_version } => {
            println!("{name}: {installed_version} installed, no longer in the registry");
        }
        UpdateCheckStatus::Failed {
            installed_version,
            reason,
        } => {
            eprintln!("error: {name} {installed_version}: could not check for updates: {reason}");
            return false;
        }
    }
    true
}

fn print_report(report: UpdateReport) -> ExitCode {
    let groups = [
        ("Updated", &report.updated),
        ("Already up to date", &report.up_to_date),
        ("Skipped (in use)", &report.skipped_busy),
        ("No longer in the registry", &report.not_in_registry),
        ("Removed during update", &report.no_longer_installed),
    ];
    if groups.iter().all(|(_, names)| names.is_empty()) && report.failed.is_empty() {
        println!("No installed packages.");
    }
    for (label, names) in groups {
        if !names.is_empty() {
            println!("{label}: {}", names.join(", "));
        }
    }
    for failure in &report.failed {
        eprintln!("Failed to update {}:", failure.name);
        errors::report(&failure.error);
    }
    exit_code(report.failed.is_empty())
}

fn both(first: ExitCode, second: ExitCode) -> ExitCode {
    exit_code(first == ExitCode::SUCCESS && second == ExitCode::SUCCESS)
}
