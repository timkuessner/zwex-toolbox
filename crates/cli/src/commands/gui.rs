use std::process::ExitCode;

use crate::errors;

pub fn gui() -> ExitCode {
    match toolbox_gui::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            errors::report(&error);
            ExitCode::FAILURE
        }
    }
}
