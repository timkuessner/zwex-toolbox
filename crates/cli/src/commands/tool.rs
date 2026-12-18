use std::ffi::OsString;
use std::process::ExitCode;

use toolbox_core::{ToolboxError, remove, run};

use super::finish;
use crate::errors;

pub fn remove_tool(name: &str) -> ExitCode {
    finish(remove(name), |()| {
        println!("Removed {name}.");
        ExitCode::SUCCESS
    })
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
    finish(run(name, args), |code| {
        let byte = (code & 0xff) as u8;
        ExitCode::from(if byte == 0 && code != 0 { 1 } else { byte })
    })
}
