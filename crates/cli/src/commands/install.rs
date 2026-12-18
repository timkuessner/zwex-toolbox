use std::io;
use std::process::ExitCode;

use toolbox_core::{InstallOutcome, ToolboxError, install_by_name, install_community};

use super::search::{self, SearchHit};
use super::{REGISTRY_URL, exit_code, is_community_reference};
use crate::errors;
use crate::ui::progress::ProgressLine;
use crate::ui::prompt;

pub fn install_reference(reference: &str, allow_unverified: bool) -> ExitCode {
    exit_code(install_one(reference, allow_unverified))
}

pub fn install_from_search(query: &str, community: bool, allow_unverified: bool) -> ExitCode {
    let hits = match search::find(query, community) {
        Ok(hits) => hits,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };
    if hits.is_empty() {
        println!("No packages matched {query:?}.");
        return ExitCode::SUCCESS;
    }

    search::print_hits(&hits, true);
    let selected: Vec<&SearchHit> = match prompt::pick_numbers(hits.len()) {
        Ok(indices) => indices.into_iter().map(|index| &hits[index]).collect(),
        Err(error) => return read_error(error),
    };
    if selected.is_empty() {
        println!("Nothing selected.");
        return ExitCode::SUCCESS;
    }

    let unverified_ok = match confirm_unverified(&selected, allow_unverified) {
        Ok(answer) => answer,
        Err(error) => return read_error(error),
    };

    let mut ok = true;
    for hit in selected {
        if hit.is_community() && !unverified_ok {
            println!("Skipped {} (unverified).", hit.reference());
            continue;
        }
        ok &= install_one(hit.reference(), hit.is_community());
    }
    exit_code(ok)
}

fn install_one(reference: &str, allow_unverified: bool) -> bool {
    if let Err(error) = check_reference(reference, allow_unverified) {
        errors::report(&error);
        return false;
    }

    let community = is_community_reference(reference);
    if community {
        eprintln!(
            "warning: {reference} is an unverified community package; Python requirements may execute dependency build code during installation"
        );
    }
    println!("Installing {reference}...");

    let mut progress = ProgressLine::new("  downloading");
    let on_progress = |downloaded, total| progress.update(downloaded, total);
    let result = if community {
        install_community(reference, allow_unverified, on_progress)
    } else {
        install_by_name(REGISTRY_URL, reference, on_progress)
    };
    progress.finish();

    match result {
        Ok(InstallOutcome::Installed) => println!("Installed {reference}."),
        Ok(InstallOutcome::AlreadyInstalled) => println!("{reference} is already installed."),
        Err(error) => {
            errors::report(&error);
            return false;
        }
    }
    true
}

fn check_reference(reference: &str, allow_unverified: bool) -> Result<(), ToolboxError> {
    match (is_community_reference(reference), allow_unverified) {
        (true, false) => Err(ToolboxError::CommunityOptInRequired),
        (false, true) => Err(ToolboxError::InvalidPackageReference(reference.to_owned())),
        _ => Ok(()),
    }
}

fn confirm_unverified(selected: &[&SearchHit], allow_unverified: bool) -> io::Result<bool> {
    let community: Vec<&str> = selected
        .iter()
        .filter(|hit| hit.is_community())
        .map(|hit| hit.reference())
        .collect();
    if community.is_empty() || allow_unverified {
        return Ok(true);
    }
    eprintln!(
        "warning: unverified community packages selected: {}",
        community.join(", ")
    );
    prompt::confirm("Install them anyway?")
}

fn read_error(error: io::Error) -> ExitCode {
    eprintln!("error: could not read your selection: {error}");
    ExitCode::FAILURE
}
