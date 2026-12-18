use std::process::ExitCode;

use toolbox_core::{
    VerificationResult, VerificationStatus, clean as clean_core, doctor as doctor_core,
    sync as sync_core, verify_installed,
};

use super::{REGISTRY_URL, exit_code, finish};
use crate::ui::Table;

pub fn sync_registry() -> ExitCode {
    finish(sync_core(REGISTRY_URL), |count| {
        println!("Synchronized the signed official registry ({count} packages).");
        ExitCode::SUCCESS
    })
}

pub fn verify(name: Option<&str>) -> ExitCode {
    finish(verify_installed(REGISTRY_URL, name), |results| {
        if results.is_empty() {
            println!("No installed packages to verify.");
        }
        let mut ok = true;
        for result in &results {
            ok &= print_verification(result);
        }
        exit_code(ok)
    })
}

fn print_verification(result: &VerificationResult) -> bool {
    let VerificationResult {
        name,
        version,
        trust,
        status,
    } = result;
    match status {
        VerificationStatus::Verified => {
            let trust = trust
                .as_ref()
                .map_or_else(|| "unknown source".to_owned(), ToString::to_string);
            println!("{name} {version}: verified ({trust})");
            return true;
        }
        VerificationStatus::Mismatch { expected, actual } => eprintln!(
            "error: {name} {version}: checksum mismatch (expected {expected}, got {actual})"
        ),
        VerificationStatus::MissingFile => {
            eprintln!("error: {name} {version}: an installed package file is missing")
        }
        VerificationStatus::Unverifiable(reason) => {
            eprintln!("warning: {name} {version}: cannot verify: {reason}")
        }
    }
    false
}

pub fn clean() -> ExitCode {
    finish(clean_core(), |count| {
        match count {
            0 => println!("Nothing to clean."),
            count => println!("Removed {count} stale temporary/cache entries."),
        }
        ExitCode::SUCCESS
    })
}

pub fn doctor() -> ExitCode {
    let report = doctor_core(REGISTRY_URL);
    let mut table = Table::new(["CHECK", "STATUS", "DETAIL"]);
    for check in &report.checks {
        let status = if check.ok { "ok" } else { "failed" };
        table.push([check.name.clone(), status.to_owned(), check.detail.clone()]);
    }
    table.print();
    exit_code(report.checks.iter().all(|check| check.ok))
}
