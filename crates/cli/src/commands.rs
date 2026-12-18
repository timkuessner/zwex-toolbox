use std::ffi::OsString;
use std::process::ExitCode;

use toolbox_core::{
    DoctorReport, InstallOutcome, Package, ToolboxError, UpdateCheckStatus, UpdateOutcome,
    UpdateReport, UpdateStatus, VerificationStatus, check_for_update, check_update_by_name,
    check_updates, clean as clean_core, community_info, doctor as doctor_core, install_by_name,
    install_community, install_update_from_release, list, package_info as official_package_info,
    remove, run, search_community_packages, search_official, sync as sync_core, update_all,
    update_by_name, verify_installed,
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

pub fn search_packages(query: &str, community: bool) -> ExitCode {
    if community {
        return match search_community_packages(query) {
            Ok(results) if results.is_empty() => {
                println!("No unverified community packages matched {query:?}.");
                ExitCode::SUCCESS
            }
            Ok(results) => {
                println!(
                    "{:<22} {:<12} {:<12} DESCRIPTION",
                    "NAME", "VERSION", "SOURCE"
                );
                for result in results {
                    println!(
                        "{:<22} {:<12} {:<12} {} ({})",
                        result.package.name,
                        result.package.version,
                        "UNVERIFIED",
                        result.package.description,
                        result.package.source.repository(),
                    );
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                errors::report(&error);
                ExitCode::FAILURE
            }
        };
    }

    match search_official(REGISTRY_URL, query) {
        Ok(results) if results.is_empty() => {
            println!("No official packages matched {query:?}.");
            ExitCode::SUCCESS
        }
        Ok(results) => {
            println!(
                "{:<18} {:<12} {:<12} DESCRIPTION",
                "NAME", "VERSION", "INSTALLED"
            );
            for result in results {
                println!(
                    "{:<18} {:<12} {:<12} {}",
                    result.name,
                    result.available_version,
                    result.installed_version.as_deref().unwrap_or("-"),
                    result.description,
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

pub fn package_info(reference: &str) -> ExitCode {
    let result = if reference.contains('/') {
        community_info(reference)
    } else {
        official_package_info(REGISTRY_URL, reference)
    };

    match result {
        Ok(package) => print_package_info(&package),
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

fn print_package_info(package: &Package) -> ExitCode {
    println!("Name:        {}", package.name);
    println!("Version:     {}", package.version);
    println!("Description: {}", package.description);
    println!("License:     {}", package.license.as_deref().unwrap_or("-"));
    println!("Runtime:     {}", package.entrypoint.runtime);
    println!("Entrypoint:  {}", package.entrypoint.path);
    println!(
        "Source:      {} ({})",
        package.source.repository(),
        package.source.trust()
    );
    println!("Artifacts:");
    for (platform, artifact) in &package.artifacts {
        println!("  {platform}: {} ({})", artifact.file, artifact.format);
    }
    ExitCode::SUCCESS
}

pub fn sync_registry() -> ExitCode {
    match sync_core(REGISTRY_URL) {
        Ok(count) => {
            println!("Synchronized the signed official registry ({count} packages).");
            ExitCode::SUCCESS
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn verify(name: &Option<String>) -> ExitCode {
    match verify_installed(REGISTRY_URL, name.as_deref()) {
        Ok(results) if results.is_empty() => {
            println!("No installed packages to verify.");
            ExitCode::SUCCESS
        }
        Ok(results) => {
            let mut failed = false;
            for result in results {
                let trust = result
                    .trust
                    .map(|tier| tier.to_string())
                    .unwrap_or_else(|| "unknown source".to_owned());
                match result.status {
                    VerificationStatus::Verified => {
                        println!("{} {}: verified ({trust})", result.name, result.version);
                    }
                    VerificationStatus::Mismatch { expected, actual } => {
                        eprintln!(
                            "error: {} {}: checksum mismatch (expected {expected}, got {actual})",
                            result.name, result.version
                        );
                        failed = true;
                    }
                    VerificationStatus::MissingFile => {
                        eprintln!(
                            "error: {} {}: an installed package file is missing",
                            result.name, result.version
                        );
                        failed = true;
                    }
                    VerificationStatus::Unverifiable(reason) => {
                        eprintln!(
                            "warning: {} {}: cannot verify: {reason}",
                            result.name, result.version
                        );
                        failed = true;
                    }
                }
            }
            if failed {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn clean() -> ExitCode {
    match clean_core() {
        Ok(0) => {
            println!("Nothing to clean.");
            ExitCode::SUCCESS
        }
        Ok(count) => {
            println!("Removed {count} stale temporary/cache entries.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn doctor() -> ExitCode {
    let report: DoctorReport = doctor_core(REGISTRY_URL);
    let mut failed = false;
    for check in report.checks {
        let status = if check.ok { "ok" } else { "failed" };
        println!("{:<18} {:<8} {}", check.name, status, check.detail);
        failed |= !check.ok;
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

pub fn install_tool(name: &str, allow_unverified: bool) -> ExitCode {
    if name.contains('/') && !allow_unverified {
        errors::report(&ToolboxError::CommunityOptInRequired);
        return ExitCode::FAILURE;
    }
    if !name.contains('/') && allow_unverified {
        errors::report(&ToolboxError::InvalidPackageReference(name.to_owned()));
        return ExitCode::FAILURE;
    }

    println!("Installing {name}...");

    let mut last = None;
    let result = if name.contains('/') {
        install_community(name, allow_unverified, |downloaded, total| {
            show_progress(downloaded, total, &mut last);
        })
    } else {
        install_by_name(REGISTRY_URL, name, |downloaded, total| {
            show_progress(downloaded, total, &mut last);
        })
    };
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
