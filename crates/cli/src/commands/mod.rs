mod gui;
pub mod info;
pub mod install;
pub mod list;
pub mod maintenance;
pub mod search;
mod self_update;
pub mod tool;
pub mod update;

use std::process::ExitCode;

use toolbox_core::ToolboxError;

pub use gui::gui;

pub(crate) const REGISTRY_URL: &str = "…";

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

pub(crate) fn is_community_reference(reference: &str) -> bool {
    reference.contains('/')
}
