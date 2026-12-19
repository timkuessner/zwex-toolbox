use std::process::ExitCode;

use toolbox_core::{
    InstallOutcome, InstallPlan, Package, TrustTier, install_package, plan_install,
    resolve_package, search_tools,
};

use super::display::{print_tools, warn_community};
use super::{REGISTRY_URL, confirm_unverified, exit_code};
use crate::errors;
use crate::ui::progress::ProgressLine;
use crate::ui::prompt;

pub fn install(reference: &str) -> ExitCode {
    match resolve_package(REGISTRY_URL, reference) {
        Ok(package) => exit_code(install_resolved(&package)),
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub fn install_from_search(query: &str) -> ExitCode {
    let listing = match search_tools(REGISTRY_URL, query) {
        Ok(listing) => listing,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };
    if let Some(error) = &listing.community_error {
        warn_community(error);
    }
    if listing.tools.is_empty() {
        println!("No tools matched {query:?}.");
        return ExitCode::SUCCESS;
    }

    print_tools(&listing.tools, true);
    let indices = match prompt::pick_numbers(listing.tools.len()) {
        Ok(indices) => indices,
        Err(error) => {
            eprintln!("error: could not read your selection: {error}");
            return ExitCode::FAILURE;
        }
    };
    if indices.is_empty() {
        println!("Nothing selected.");
        return ExitCode::SUCCESS;
    }

    let mut ok = true;
    for index in indices {
        ok &= match resolve_package(REGISTRY_URL, &listing.tools[index].repository) {
            Ok(package) => install_resolved(&package),
            Err(error) => {
                errors::report(&error);
                false
            }
        };
    }
    exit_code(ok)
}

pub(crate) fn install_resolved(package: &Package) -> bool {
    let name = package.name();
    let version = package.version();

    let plan = match plan_install(package) {
        Ok(plan) => plan,
        Err(error) => {
            errors::report(&error);
            return false;
        }
    };
    let action = match &plan {
        InstallPlan::UpToDate => {
            println!("{name} is already installed and up to date.");
            return true;
        }
        InstallPlan::Install => "Install",
        InstallPlan::Update { .. } => "Update",
        InstallPlan::Reinstall => "Reinstall",
    };

    if package.trust() == TrustTier::Unverified {
        if package
            .manifest
            .dependencies
            .as_ref()
            .is_some_and(|d| d.requirements.is_some())
        {
            eprintln!(
                "note: installing its Python requirements may run build code from those dependencies."
            );
        }
        if !confirm_unverified(package.repository(), action) {
            println!("Skipped {name} ({}).", package.repository());
            return false;
        }
    }

    match &plan {
        InstallPlan::Update { from } => println!("Updating {name} {from} -> {version}..."),
        InstallPlan::Reinstall => println!("Reinstalling {name} {version}..."),
        _ => println!(
            "Installing {name} {version} from {}...",
            package.repository()
        ),
    }

    let mut progress = ProgressLine::new("  downloading");
    let result = install_package(package, |downloaded, total| {
        progress.update(downloaded, total)
    });
    progress.finish();

    match result {
        Ok(InstallOutcome::Installed) => println!("Installed {name} {version}."),
        Ok(InstallOutcome::Updated { from }) => println!("Updated {name} {from} -> {version}."),
        Ok(InstallOutcome::Reinstalled) => println!("Reinstalled {name} {version}."),
        Ok(InstallOutcome::UpToDate) => println!("{name} is already installed and up to date."),
        Err(error) => {
            errors::report(&error);
            return false;
        }
    }
    true
}
