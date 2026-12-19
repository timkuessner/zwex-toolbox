use std::error::Error;

use toolbox_core::ToolboxError;

pub fn report(error: &ToolboxError) {
    eprintln!("error: {error}");
    report_chain(error);
    if let Some(hint) = hint(error) {
        eprintln!("hint: {hint}");
    }
}

pub fn report_chain(error: &(dyn Error + 'static)) {
    let mut cause = error.source();
    while let Some(source) = cause {
        eprintln!("  caused by: {source}");
        cause = source.source();
    }
}

fn hint(error: &ToolboxError) -> Option<String> {
    use ToolboxError::*;
    Some(match error {
        Network(_) | DownloadInterrupted(_) => "check your internet connection and try again.".into(),
        Http(status) if status.as_u16() == 404 => "the registry, zwex.json or release asset was not found.".into(),
        GithubRateLimited => "GitHub's unauthenticated API quota is used up; retry after the rate-limit window resets.".into(),
        ChecksumMismatch { .. } => "the download did not match the SHA-256 in zwex.json and was discarded.".into(),
        Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => "check permissions on the zwex-toolbox data directory.".into(),
        InvalidName(_) => "tool names may contain lowercase letters, digits and hyphens only.".into(),
        UnknownTool(name) => format!("run `zwex search {name}`, or install a community tool with `zwex install OWNER/REPO`."),
        NotInstalled(name) => format!("run `zwex install {name}` first, or `zwex --help` for commands."),
        ToolBusy(name) => format!("close running instances of {name} and retry."),
        InstanceBusy => "another zwex command is active; retry after it exits.".into(),
        StoreBusy => "another zwex instance is changing the installed tools; retry.".into(),
        UnsupportedPlatform { name, platform } => format!("{name} has no build for {platform}."),
        BadRegistry => "the official registry is invalid or outdated; retry later or run `zwex update self`.".into(),
        InvalidManifest(_) | UnsupportedManifestSchema(_) => "the tool's zwex.json does not follow the schema 1 format.".into(),
        InvalidPackageReference(_) => "community references look like OWNER/REPO, and the repository needs the zwex-tool-unverified topic.".into(),
        ManifestMismatch { .. } => "the repository's zwex.json differs from the reviewed copy in the signed registry, so nothing was installed. Please report this.".into(),
        NameConflict { name, .. } => format!("run `zwex remove {name}` first if you want to replace it."),
        HookFailed { .. } => "see the hook output above. `zwex remove NAME --force` removes a tool without running its hook.".into(),
        IntegrityCheckFailed { name, .. } => format!("the installed files no longer match what was verified at install time; reinstall with `zwex install {name}` (or `zwex install OWNER/REPO`)."),
        Archive(_) => "only safe regular files and directories are extracted; links and unsafe paths are rejected.".into(),
        PythonUnavailable => "install Python 3 with venv support (e.g. python3-venv on Debian/Ubuntu) and make sure it is on PATH.".into(),
        PythonEnvironmentInvalid => "reinstall the tool to recreate its Python environment.".into(),
        RuntimeCommandFailed { .. } => "check the Python/pip output above, the requirements file and your network.".into(),
        RuntimeConfiguration(_) => "check your PATH for invalid entries and retry.".into(),
        BadPackageMetadata => "reinstall the tool, or remove it with `zwex remove NAME --force`.".into(),
        InvalidChecksum => "the published checksum must be a 64-character SHA-256 hex digest.".into(),
        DownloadTooLarge { .. } => "the server sent more data than allowed; the download was discarded.".into(),
        BadInstalled => "delete installed.json in the zwex-toolbox data directory and reinstall.".into(),
        UnsupportedSchema(_) => "this zwex is too old for the published data; run `zwex update self`.".into(),
        Signature(_) => "signature verification failed; if a release was just published, wait and retry.".into(),
        SmokeTest(_) => "the downloaded update did not run correctly and was not installed.".into(),
        UpdateNotNewer => "you are already on the newest version.".into(),
        RolledBack(_) => "the previous executable was restored; the update was not kept.".into(),
        RollbackFailed { backup } => format!("restore it manually from {backup:?}."),
        _ => return None,
    })
}
