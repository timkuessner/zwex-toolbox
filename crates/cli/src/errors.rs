use std::error::Error;

use toolbox_core::ToolboxError;

pub fn report(error: &ToolboxError) {
    eprintln!("error: {error}");
    report_chain(error);
    print_hint(error);
}

pub fn report_chain(error: &(dyn Error + 'static)) {
    let mut cause = error.source();
    while let Some(source) = cause {
        eprintln!("  caused by: {source}");
        cause = source.source();
    }
}

fn print_hint(error: &ToolboxError) {
    use ToolboxError::*;

    match error {
        Network(_) | DownloadInterrupted(_) => {
            eprintln!("hint: check your internet connection and try again.");
        }
        Http(status) if status.as_u16() == 404 => {
            eprintln!("hint: the requested registry or release asset was not found.");
        }
        ChecksumMismatch { .. } => {
            eprintln!("hint: download did not match its SHA-256 checksum and was discarded.");
        }
        Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            eprintln!("hint: check permissions on the zwex-toolbox data directory and executable.");
        }
        InvalidName(_) => {
            eprintln!("hint: tool names may contain lowercase letters, digits and hyphens only.");
        }
        UnknownTool(_) => eprintln!("hint: run `zwex list` to see available tools."),
        NotInstalled(name) => eprintln!("hint: run `zwex install {name}` first."),
        ToolBusy(name) => eprintln!("hint: close running instances of {name} and retry."),
        InstanceBusy => eprintln!("hint: another zwex command is active; retry after it exits."),
        StoreBusy => {
            eprintln!(
                "hint: another zwex instance is committing an installed-tools change; retry."
            );
        }
        UnsupportedPlatform { name, platform } => {
            eprintln!("hint: {name} has no build for {platform}.");
        }
        BadRegistry => eprintln!("hint: check the registry JSON and its schema-1 entries."),
        InvalidChecksum => {
            eprintln!("hint: the published checksum must be a 64-character SHA-256 hex digest.");
        }
        DownloadTooLarge { .. } => {
            eprintln!("hint: the server sent more data than allowed; the download was discarded.");
        }
        BadInstalled => {
            eprintln!(
                "hint: delete installed.json in the zwex-toolbox data directory and reinstall."
            );
        }
        UnsupportedSchema(_) => {
            eprintln!("hint: this zwex is too old for the published data; run `zwex self-update`.");
        }
        Signature(_) => {
            eprintln!(
                "hint: signature verification failed; if a release was just published, wait and retry."
            );
        }
        SmokeTest(_) => {
            eprintln!("hint: the downloaded update did not run correctly and was not installed.");
        }
        UpdateNotNewer => {
            eprintln!("hint: run `zwex self-update --check` to see the latest version.");
        }
        RolledBack(_) => {
            eprintln!("hint: the previous executable was restored; the update was not kept.");
        }
        RollbackFailed { backup } => {
            eprintln!("hint: restore the executable manually from {backup:?}.");
        }
        _ => {}
    }
}
