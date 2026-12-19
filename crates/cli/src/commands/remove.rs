use std::process::ExitCode;

use super::finish;

pub fn remove(name: &str, force: bool) -> ExitCode {
    finish(toolbox_core::remove(name, force), |()| {
        println!("Removed {name}.");
        ExitCode::SUCCESS
    })
}
