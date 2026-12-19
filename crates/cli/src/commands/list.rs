use std::process::ExitCode;

use toolbox_core::{list_available, list_installed};

use super::display::{print_tools, warn_community};
use super::{REGISTRY_URL, finish};

pub fn list(installed_only: bool) -> ExitCode {
    if installed_only {
        return finish(list_installed(REGISTRY_URL), |tools| {
            if tools.is_empty() {
                println!("No tools installed.");
            } else {
                print_tools(&tools, false);
            }
            ExitCode::SUCCESS
        });
    }
    finish(list_available(REGISTRY_URL), |listing| {
        if listing.tools.is_empty() {
            println!("No tools found.");
        } else {
            print_tools(&listing.tools, false);
        }
        if let Some(error) = &listing.community_error {
            warn_community(error);
        }
        ExitCode::SUCCESS
    })
}
