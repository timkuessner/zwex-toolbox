mod display;
pub mod install;
pub mod list;
pub mod remove;
pub mod run;
pub mod search;
mod self_update;
pub mod update;

use std::process::ExitCode;

use toolbox_core::ToolboxError;

use crate::ui::prompt;

pub(crate) const REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/timkuessner/zwex-registry/main/registry.json";

pub(crate) fn finish<T>(
    result: Result<T, ToolboxError>,
    on_success: impl FnOnce(T) -> ExitCode,
) -> ExitCode {
    match result {
        Ok(value) => on_success(value),
        Err(error) => {
            crate::errors::report(&error);
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn exit_code(ok: bool) -> ExitCode {
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub(crate) fn confirm_unverified(repository: &str, action: &str) -> bool {
    eprintln!(
        "warning: {repository} is an UNVERIFIED community tool. It has not been reviewed and runs with your user's permissions."
    );
    prompt::confirm(&format!("{action} it anyway?"))
}
