use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use semver::Version;
use serde::Deserialize;

use crate::checksum::is_valid_sha256;
use crate::crypto;
use crate::download::download_verified;
use crate::error::ToolboxError;
use crate::http::fetch_signed;
use crate::platform::{make_executable, platform_key};

const MAX_VERSION_INPUT_LEN: usize = 40;
const BACKUP_ATTEMPTS: usize = 32;
static BACKUP_COUNTER: AtomicU64 = AtomicU64::new(0);
const UPDATE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
struct UpdateManifest {
    version: String,
    assets: BTreeMap<String, UpdateAsset>,
}

#[derive(Deserialize)]
struct SchemaProbe {
    schema: u32,
}

#[derive(Debug, Deserialize)]
struct UpdateAsset {
    file: String,
    sha256: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate,
    Available(Version),
}

pub fn parse_version(input: &str) -> Result<Version, ToolboxError> {
    let trimmed = input.trim();
    let without_prefix = trimmed.strip_prefix('v').unwrap_or(trimmed);

    Version::parse(without_prefix).map_err(|source| ToolboxError::InvalidVersion {
        input: trimmed.chars().take(MAX_VERSION_INPUT_LEN).collect(),
        source,
    })
}

pub fn compare_versions(current: &str, latest: &str) -> Result<UpdateStatus, ToolboxError> {
    let current = parse_version(current)?;
    let latest = parse_version(latest)?;

    if latest > current {
        Ok(UpdateStatus::Available(latest))
    } else {
        Ok(UpdateStatus::UpToDate)
    }
}

pub fn check_for_update(
    current_version: &str,
    base_url: &str,
) -> Result<UpdateStatus, ToolboxError> {
    let manifest = fetch_update_manifest(base_url)?;

    compare_versions(current_version, &manifest.version)
}

fn verify_version_output(
    stdout: &str,
    success: bool,
    expected: &Version,
) -> Result<(), ToolboxError> {
    let reported = stdout.split_whitespace().last().unwrap_or("");
    if success && reported == expected.to_string() {
        Ok(())
    } else {
        Err(ToolboxError::SmokeTest(format!(
            "expected version {expected}, got {:?}",
            stdout.trim()
        )))
    }
}

fn smoke_test(binary: &Path, expected: &Version) -> Result<(), ToolboxError> {
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .map_err(|error| ToolboxError::SmokeTest(format!("could not start it: {error}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    verify_version_output(&stdout, output.status.success(), expected)
}

fn create_backup(current: &Path) -> Result<PathBuf, ToolboxError> {
    let parent = current.parent().ok_or_else(|| {
        ToolboxError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the current executable has no parent directory",
        ))
    })?;
    let filename = current
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("zwex-toolbox");

    for _ in 0..BACKUP_ATTEMPTS {
        let counter = BACKUP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let backup = parent.join(format!(
            ".{filename}.backup-{}-{counter}",
            std::process::id()
        ));

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o700);
        }

        let mut backup_file = match options.open(&backup) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        };

        let result = (|| -> std::io::Result<()> {
            let mut current_file = File::open(current)?;
            std::io::copy(&mut current_file, &mut backup_file)?;
            backup_file.flush()?;
            backup_file.sync_all()
        })();

        if let Err(error) = result {
            drop(backup_file);
            let _ = fs::remove_file(&backup);
            return Err(error.into());
        }

        drop(backup_file);
        if let Err(error) = make_executable(&backup) {
            let _ = fs::remove_file(&backup);
            return Err(error.into());
        }
        return Ok(backup);
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique self-update backup file",
    )
    .into())
}

fn install_binary(new_binary: &Path, expected: &Version) -> Result<(), ToolboxError> {
    make_executable(new_binary)?;
    smoke_test(new_binary, expected)?;

    let current = std::env::current_exe()?;
    let backup = create_backup(&current)?;

    if let Err(error) = self_replace::self_replace(new_binary) {
        let _ = fs::remove_file(&backup);
        return Err(error.into());
    }

    if let Err(problem) = smoke_test(&current, expected) {
        return match self_replace::self_replace(&backup) {
            Ok(()) => {
                let _ = fs::remove_file(&backup);
                Err(ToolboxError::RolledBack(problem.to_string()))
            }
            Err(_) => Err(ToolboxError::RollbackFailed { backup }),
        };
    }

    let _ = fs::remove_file(&backup);
    Ok(())
}

pub fn install_update_from_release(
    base_url: &str,
    current_version: &str,
    version: &Version,
) -> Result<(), ToolboxError> {
    if *version <= parse_version(current_version)? {
        return Err(ToolboxError::UpdateNotNewer);
    }

    let manifest = fetch_update_manifest(base_url)?;

    let manifest_version = parse_version(&manifest.version)?;

    if &manifest_version != version {
        return Err(ToolboxError::UpdateManifestChanged);
    }

    let platform = platform_key();

    let asset =
        manifest
            .assets
            .get(&platform)
            .ok_or_else(|| ToolboxError::UnsupportedPlatform {
                name: "zwex-toolbox".to_owned(),
                platform: platform.clone(),
            })?;

    let asset_url = format!("{}/{}", base_url.trim_end_matches('/'), asset.file);

    let expected = asset.sha256.to_ascii_lowercase();

    let current = std::env::current_exe()?;
    let download_directory = current.parent().ok_or_else(|| {
        ToolboxError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the current executable has no parent directory",
        ))
    })?;

    let new_binary = download_verified(
        &asset_url,
        download_directory,
        &asset.file,
        &expected,
        |_, _| {},
    )?;

    let result = install_binary(&new_binary, version);
    let _ = fs::remove_file(&new_binary);

    result
}

fn is_safe_update_filename(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

fn is_safe_update_platform(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
}

fn fetch_update_manifest(base_url: &str) -> Result<UpdateManifest, ToolboxError> {
    let base_url = base_url.trim_end_matches('/');

    let manifest_url = format!("{base_url}/update.json");
    let body = fetch_signed(&manifest_url, crypto::verify_update)?;

    let probe: SchemaProbe =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadUpdateManifest)?;
    if probe.schema != UPDATE_SCHEMA_VERSION {
        return Err(ToolboxError::UnsupportedSchema(probe.schema));
    }

    let manifest: UpdateManifest =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadUpdateManifest)?;

    if manifest.assets.is_empty() || manifest.assets.len() > 32 {
        return Err(ToolboxError::BadUpdateManifest);
    }

    for (platform, asset) in &manifest.assets {
        if !is_safe_update_platform(platform)
            || !is_safe_update_filename(&asset.file)
            || !is_valid_sha256(&asset.sha256)
        {
            return Err(ToolboxError::BadUpdateManifest);
        }
    }

    parse_version(&manifest.version)?;

    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_version_accepts_prefix_and_whitespace() {
        assert_eq!(parse_version("v0.2.0").unwrap(), Version::new(0, 2, 0));
        assert_eq!(parse_version("  1.2.3\n").unwrap(), Version::new(1, 2, 3));
    }

    #[test]
    fn parse_version_rejects_invalid_input_and_limits_error_length() {
        let invalid = "not-a-version-".repeat(10);
        let error = parse_version(&invalid).unwrap_err();
        match error {
            ToolboxError::InvalidVersion { input, .. } => {
                assert_eq!(input.chars().count(), MAX_VERSION_INPUT_LEN);
            }
            other => panic!("expected InvalidVersion, got {other:?}"),
        }
    }

    #[test]
    fn compare_versions_detects_newer_equal_and_older_versions() {
        assert_eq!(
            compare_versions("0.2.0", "0.3.0").unwrap(),
            UpdateStatus::Available(Version::new(0, 3, 0))
        );
        assert_eq!(
            compare_versions("0.2.0", "0.2.0").unwrap(),
            UpdateStatus::UpToDate
        );
        assert_eq!(
            compare_versions("1.0.0", "0.9.9").unwrap(),
            UpdateStatus::UpToDate
        );
    }

    #[test]
    fn version_output_requires_success_and_exact_version() {
        let expected = Version::new(0, 2, 0);
        assert!(verify_version_output("zwex-toolbox 0.2.0\n", true, &expected).is_ok());
        assert!(verify_version_output("zwex-toolbox 0.1.0\n", true, &expected).is_err());
        assert!(verify_version_output("zwex-toolbox 0.2.0\n", false, &expected).is_err());
    }
}
