use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ToolboxError {
    #[error("could not reach the server")]
    Network(#[source] reqwest::Error),

    #[error("server returned HTTP {0}")]
    Http(reqwest::StatusCode),

    #[error("server response exceeded the {limit}-byte limit")]
    ResponseTooLarge { limit: usize },

    #[error("server response was not valid UTF-8")]
    InvalidResponseText(#[source] std::string::FromUtf8Error),

    #[error("invalid version string {input:?}")]
    InvalidVersion {
        input: String,
        #[source]
        source: semver::Error,
    },

    #[error("the registry file is malformed or contains invalid entries")]
    BadRegistry,

    #[error("invalid package manifest: {0}")]
    InvalidManifest(String),

    #[error("unsupported package manifest schema {0}; this version supports schema 1")]
    UnsupportedManifestSchema(u32),

    #[error("invalid community package reference {0:?}; expected OWNER/REPO")]
    InvalidPackageReference(String),

    #[error("community packages are unverified; pass --allow-unverified to install")]
    CommunityOptInRequired,

    #[error("GitHub API rate limit reached")]
    GithubRateLimited,

    #[error("archive extraction failed: {0}")]
    Archive(String),

    #[error("execution with the {0} runtime is not implemented in this version of zwex")]
    UnsupportedRuntime(String),

    #[error(
        "Python 3 with venv support was not found on PATH; install Python 3 with the venv module to install this package"
    )]
    PythonUnavailable,

    #[error(
        "the installed package Python environment is missing or invalid; reinstall the package"
    )]
    PythonEnvironmentInvalid,

    #[error("could not configure the package Python environment: {0}")]
    RuntimeConfiguration(String),

    #[error("{operation} failed with exit status {status:?}")]
    RuntimeCommandFailed {
        operation: &'static str,
        status: Option<i32>,
    },

    #[error("installed package metadata is malformed")]
    BadPackageMetadata,

    #[error("unsupported metadata schema {0}; this version supports schema 1")]
    UnsupportedSchema(u32),

    #[error("invalid tool name {0:?}")]
    InvalidName(String),

    #[error("no tool named {0:?} in the registry")]
    UnknownTool(String),

    #[error("tool {0:?} is not installed")]
    NotInstalled(String),

    #[error("tool {0:?} is currently running or being modified by another zwex instance")]
    ToolBusy(String),

    #[error("another zwex instance is performing an incompatible operation")]
    InstanceBusy,

    #[error("the installed-tools metadata is being modified by another zwex instance")]
    StoreBusy,

    #[error("no build of {name} for {platform}")]
    UnsupportedPlatform { name: String, platform: String },

    #[error("the expected checksum is not a valid SHA-256 hex digest")]
    InvalidChecksum,

    #[error("the download was interrupted")]
    DownloadInterrupted(#[source] std::io::Error),

    #[error("the download exceeded the {limit}-byte limit")]
    DownloadTooLarge { limit: u64 },

    #[error("checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },

    #[error("the installed tool list is malformed")]
    BadInstalled,

    #[error("file operation failed")]
    Io(#[from] std::io::Error),

    #[error("could not start tool")]
    Spawn(#[source] std::io::Error),

    #[error("the new version failed its self-test: {0}")]
    SmokeTest(String),

    #[error("the new version failed after installation; the previous version was restored ({0})")]
    RolledBack(String),

    #[error("restoring the previous version failed; the backup is available at {backup}")]
    RollbackFailed { backup: PathBuf },

    #[error("cryptographic signature verification failed: {0}")]
    Signature(String),

    #[error("the self-update manifest is malformed")]
    BadUpdateManifest,

    #[error("the self-update manifest changed between checking and downloading")]
    UpdateManifestChanged,

    #[error("the offered update is not newer than the running version")]
    UpdateNotNewer,
}
