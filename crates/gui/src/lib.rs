use std::io;

use toolbox_core::ToolboxError;

pub fn run() -> Result<(), ToolboxError> {
    Err(ToolboxError::Io(io::Error::new(
        io::ErrorKind::Unsupported,
        "the gui is not implemented yet; run `zwex --help` for the CLI",
    )))
}
