use std::ffi::OsString;
use std::process::ExitCode;

use toolbox_core::{ToolboxError, TrustTier, installed_tool};

use super::{confirm_unverified, finish};
use crate::errors;

pub fn run(args: &[OsString]) -> ExitCode {
    let Some((name, args)) = args.split_first() else {
        eprintln!("error: missing tool name");
        return ExitCode::FAILURE;
    };
    let Some(name) = name.to_str() else {
        errors::report(&ToolboxError::InvalidName(format!("{name:?}")));
        return ExitCode::FAILURE;
    };

    let tool = match installed_tool(name) {
        Ok(tool) => tool,
        Err(error) => {
            errors::report(&error);
            return ExitCode::FAILURE;
        }
    };
    if tool.source.trust() == TrustTier::Unverified
        && !confirm_unverified(tool.source.repository(), "Run")
    {
        return ExitCode::FAILURE;
    }

    finish(toolbox_core::run(name, args), |code| {
        let byte = (code & 0xff) as u8;
        ExitCode::from(if byte == 0 && code != 0 { 1 } else { byte })
    })
}
