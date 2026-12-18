use std::process::ExitCode;

use toolbox_core::{ToolboxError, UpdateStatus, check_for_update, install_update_from_release};

use super::finish;

const DOWNLOAD_BASE: &str = "https://github.com/timkuessner/zwex-toolbox/releases/latest/download";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

pub(super) fn self_update(check: bool) -> ExitCode {
    finish(try_self_update(check), |()| ExitCode::SUCCESS)
}

fn try_self_update(check: bool) -> Result<(), ToolboxError> {
    let version = match check_for_update(CURRENT_VERSION, DOWNLOAD_BASE)? {
        UpdateStatus::UpToDate => {
            println!("zwex: up to date ({CURRENT_VERSION})");
            return Ok(());
        }
        UpdateStatus::Available(version) => version,
    };

    println!("zwex: update available ({CURRENT_VERSION} -> {version})");
    if check {
        return Ok(());
    }

    println!("Downloading and verifying zwex {version}...");
    install_update_from_release(DOWNLOAD_BASE, CURRENT_VERSION, &version)?;
    println!("Updated zwex to {version}.");
    Ok(())
}
