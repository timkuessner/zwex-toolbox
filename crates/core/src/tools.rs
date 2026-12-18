use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::archive::extract_archive;
use crate::checksum::sha256_file;
use crate::community::{
    CommunitySearchResult, community_package_info, resolve_community_package, search_community,
};
use crate::download::download_verified;
use crate::error::ToolboxError;
use crate::locks::{try_metadata_lock, try_tool_lock};
use crate::package::{
    Package, PackageArtifact, PackageFormat, PackageRuntime, PackageSource, TrustTier,
    validate_relative_package_path,
};
use crate::platform::{make_executable, platform_key};
use crate::registry::{
    ToolEntry, current_platform_asset, fetch_registry, sync_registry, validate_entry,
    validate_tool_name,
};
use crate::store::{
    check_store_writable, clean_store, prepare_directory, read_installed, store_root, temp_root,
    tool_binary_path, tools_root, update_installed, write_atomic,
};

const INSTALLED_METADATA_FILENAME: &str = "zwex-installed.json";
const MAX_INSTALLED_METADATA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_INSTALLED_FILES: usize = 10_000;
const MAX_INSTALLED_BYTES: u64 = 1024 * 1024 * 1024;
static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct ToolStatus {
    pub name: String,
    pub description: String,
    pub available_version: String,
    pub installed_version: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed,
    AlreadyInstalled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateOutcome {
    Updated,
    UpToDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckStatus {
    Available {
        installed_version: String,
        available_version: String,
    },
    UpToDate {
        version: String,
    },
    NotInRegistry {
        installed_version: String,
    },
}

#[derive(Debug, Clone)]
pub struct ToolUpdateCheck {
    pub name: String,
    pub status: UpdateCheckStatus,
}

#[derive(Debug, Default)]
pub struct UpdateReport {
    pub updated: Vec<String>,
    pub up_to_date: Vec<String>,
    pub skipped_busy: Vec<String>,
    pub not_in_registry: Vec<String>,
    pub no_longer_installed: Vec<String>,
    pub failed: Vec<UpdateFailure>,
}

#[derive(Debug)]
pub struct UpdateFailure {
    pub name: String,
    pub error: ToolboxError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledPackageMetadata {
    schema: u32,
    manifest_schema: u32,
    name: String,
    version: String,
    format: PackageFormat,
    runtime: PackageRuntime,
    entrypoint: String,
    source: PackageSource,
    platform: String,
    artifact_sha256: String,
    files: Vec<InstalledFileMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledFileMetadata {
    path: String,
    sha256: String,
}

#[derive(Debug, Clone)]
pub struct VerificationResult {
    pub name: String,
    pub version: String,
    pub trust: Option<TrustTier>,
    pub status: VerificationStatus,
}

#[derive(Debug, Clone)]
pub enum VerificationStatus {
    Verified,
    Mismatch { expected: String, actual: String },
    MissingFile,
    Unverifiable(String),
}

#[derive(Debug, Clone)]
pub struct DoctorCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

pub fn install(
    entry: &ToolEntry,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    validate_entry(entry)?;
    let package = Package::from_legacy(entry)?;
    let _lock = try_tool_lock(&entry.name, true)?
        .ok_or_else(|| ToolboxError::ToolBusy(entry.name.clone()))?;
    install_package_locked(&package, progress)
}

pub fn install_community(
    reference: &str,
    allow_unverified: bool,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    if !allow_unverified {
        return Err(ToolboxError::CommunityOptInRequired);
    }
    let package = resolve_community_package(reference)?;
    if !matches!(&package.source, PackageSource::Unverified { .. }) {
        return Err(ToolboxError::BadPackageMetadata);
    }
    let _lock = try_tool_lock(&package.name, true)?
        .ok_or_else(|| ToolboxError::ToolBusy(package.name.clone()))?;
    install_package_locked(&package, progress)
}

fn install_package_locked(
    package: &Package,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    package.validate()?;

    let (selected_platform, artifact) = package.artifact_for_current_platform()?;
    let installed = read_installed()?;
    if installed.get(&package.name).map(String::as_str) == Some(package.version.as_str())
        && installed_package_matches(package, artifact, selected_platform)?
    {
        return Ok(InstallOutcome::AlreadyInstalled);
    }

    let root = store_root()?;
    prepare_directory(&root)?;
    let temp_directory = temp_root()?;
    prepare_directory(&temp_directory)?;
    let tools_directory = tools_root()?;
    prepare_directory(&tools_directory)?;
    let tool_directory = tools_directory.join(&package.name);
    prepare_directory(&tool_directory)?;

    let stage_directory = create_unique_directory(&temp_directory, "package-stage")?;
    let artifact_path = match download_verified(
        &artifact.url,
        &temp_directory,
        &artifact.file,
        &artifact.sha256,
        progress,
    ) {
        Ok(path) => path,
        Err(error) => {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(error);
        }
    };

    let prepare_result =
        prepare_package_contents(package, artifact, &artifact_path, &stage_directory);
    let _ = fs::remove_file(&artifact_path);
    if let Err(error) = prepare_result {
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }

    let files = match collect_installed_files(&stage_directory) {
        Ok(files) => files,
        Err(error) => {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(ToolboxError::Archive(error));
        }
    };
    let metadata = InstalledPackageMetadata {
        schema: 1,
        manifest_schema: package.manifest_schema,
        name: package.name.clone(),
        version: package.version.clone(),
        format: artifact.format,
        runtime: package.entrypoint.runtime,
        entrypoint: package.entrypoint.path.clone(),
        source: package.source.clone(),
        platform: selected_platform.to_owned(),
        artifact_sha256: artifact.sha256.to_ascii_lowercase(),
        files,
    };
    let metadata_path = stage_directory.join(INSTALLED_METADATA_FILENAME);
    let serialized = match serde_json::to_vec_pretty(&metadata) {
        Ok(serialized) => serialized,
        Err(_) => {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(ToolboxError::BadPackageMetadata);
        }
    };
    if let Err(error) = write_atomic(&metadata_path, &serialized) {
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error);
    }

    let destination = tool_directory.join(&package.version);
    let metadata_lock = match try_metadata_lock() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(ToolboxError::StoreBusy);
        }
        Err(error) => {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(error);
        }
    };

    let destination_exists = match path_exists_no_follow(&destination) {
        Ok(exists) => exists,
        Err(error) => {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(error);
        }
    };
    let backup = if destination_exists {
        let metadata = match fs::symlink_metadata(&destination) {
            Ok(metadata) => metadata,
            Err(error) => {
                let _ = fs::remove_dir_all(&stage_directory);
                return Err(error.into());
            }
        };
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(ToolboxError::BadPackageMetadata);
        }
        let backup = unique_path(&temp_directory, "package-backup");
        if let Err(error) = fs::rename(&destination, &backup) {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(error.into());
        }
        Some(backup)
    } else {
        None
    };

    if let Err(error) = fs::rename(&stage_directory, &destination) {
        if let Some(backup_path) = backup.as_ref()
            && fs::rename(backup_path, &destination).is_err()
        {
            let _ = fs::remove_dir_all(&stage_directory);
            return Err(ToolboxError::RollbackFailed {
                backup: backup_path.clone(),
            });
        }
        let _ = fs::remove_dir_all(&stage_directory);
        return Err(error.into());
    }

    if let Err(error) = update_installed(&metadata_lock, &package.name, Some(&package.version)) {
        if let Err(remove_error) = fs::remove_dir_all(&destination) {
            if let Some(backup_path) = backup.as_ref() {
                return Err(ToolboxError::RollbackFailed {
                    backup: backup_path.clone(),
                });
            }
            return Err(remove_error.into());
        }
        if let Some(backup_path) = backup.as_ref()
            && fs::rename(backup_path, &destination).is_err()
        {
            return Err(ToolboxError::RollbackFailed {
                backup: backup_path.clone(),
            });
        }
        return Err(error);
    }

    drop(metadata_lock);
    if let Some(backup_path) = backup {
        let _ = fs::remove_dir_all(backup_path);
    }
    prune_old_versions(&tool_directory, &package.version);
    Ok(InstallOutcome::Installed)
}

fn prepare_package_contents(
    package: &Package,
    artifact: &PackageArtifact,
    artifact_path: &Path,
    stage_directory: &Path,
) -> Result<(), ToolboxError> {
    match artifact.format {
        PackageFormat::Binary => {
            let relative = Path::new(&package.entrypoint.path);
            create_entrypoint_parent_directories(stage_directory, relative)?;
            let destination = stage_directory.join(relative);
            fs::rename(artifact_path, &destination)?;
        }
        PackageFormat::TarGz | PackageFormat::Zip => {
            extract_archive(artifact_path, artifact.format, stage_directory)?;
        }
    }

    let metadata_path = stage_directory.join(INSTALLED_METADATA_FILENAME);
    if path_exists_no_follow(&metadata_path)? {
        return Err(ToolboxError::Archive(format!(
            "archive may not contain the reserved {INSTALLED_METADATA_FILENAME} file"
        )));
    }

    let entrypoint = validate_entrypoint(stage_directory, &package.entrypoint.path)?;
    if package.entrypoint.runtime == PackageRuntime::Native {
        make_executable(&entrypoint)?;
    }
    Ok(())
}

fn create_entrypoint_parent_directories(root: &Path, relative: &Path) -> Result<(), ToolboxError> {
    if let Some(parent) = relative.parent()
        && !parent.as_os_str().is_empty()
    {
        let mut current = root.to_path_buf();
        for component in parent.components() {
            current.push(component.as_os_str());
            match fs::symlink_metadata(&current) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                    return Err(ToolboxError::InvalidManifest(
                        "entrypoint parent is not a real directory".to_owned(),
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    fs::create_dir(&current)?;
                    crate::platform::make_directory_private(&current)?;
                }
                Err(error) => return Err(error.into()),
            }
        }
    }
    Ok(())
}

fn validate_entrypoint(root: &Path, relative: &str) -> Result<PathBuf, ToolboxError> {
    validate_relative_package_path(relative)?;
    let mut current = root.to_path_buf();
    let components: Vec<_> = relative.split('/').collect();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolboxError::InvalidManifest(format!(
                    "declared entrypoint {relative:?} does not exist"
                ))
            } else {
                ToolboxError::Io(error)
            }
        })?;
        if metadata.file_type().is_symlink()
            || (index + 1 == components.len() && !metadata.is_file())
            || (index + 1 < components.len() && !metadata.is_dir())
        {
            return Err(ToolboxError::InvalidManifest(format!(
                "declared entrypoint {relative:?} is not a regular file inside the package"
            )));
        }
    }
    Ok(current)
}

fn create_unique_directory(parent: &Path, prefix: &str) -> Result<PathBuf, ToolboxError> {
    for _ in 0..32 {
        let counter = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".{prefix}-{}-{counter}.tmp", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => {
                if let Err(error) = crate::platform::make_directory_private(&path) {
                    let _ = fs::remove_dir(&path);
                    return Err(error.into());
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique package staging directory",
    )
    .into())
}

fn unique_path(parent: &Path, prefix: &str) -> PathBuf {
    let counter = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(".{prefix}-{}-{counter}.tmp", std::process::id()))
}

fn path_exists_no_follow(path: &Path) -> Result<bool, ToolboxError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn read_package_metadata(
    name: &str,
    version: &str,
) -> Result<Option<InstalledPackageMetadata>, ToolboxError> {
    let store = store_root()?;
    let tools = tools_root()?;
    let package_directory = tools.join(name);
    let version_directory = package_directory.join(version);
    for directory in [&store, &tools, &package_directory, &version_directory] {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(ToolboxError::BadPackageMetadata);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
    }

    let path = version_directory.join(INSTALLED_METADATA_FILENAME);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(ToolboxError::BadPackageMetadata);
        }
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.len() > MAX_INSTALLED_METADATA_BYTES {
        return Err(ToolboxError::BadPackageMetadata);
    }

    let body = fs::read(path)?;
    let metadata: InstalledPackageMetadata =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadPackageMetadata)?;
    if metadata.schema != 1
        || metadata.manifest_schema != 1
        || metadata.name != name
        || metadata.version != version
        || validate_relative_package_path(&metadata.entrypoint).is_err()
        || metadata
            .entrypoint
            .eq_ignore_ascii_case(INSTALLED_METADATA_FILENAME)
        || !crate::checksum::is_valid_sha256(&metadata.artifact_sha256)
        || (metadata.platform != "any" && metadata.platform != platform_key())
        || (metadata.format == PackageFormat::Binary && metadata.runtime != PackageRuntime::Native)
        || metadata.files.is_empty()
        || metadata.files.len() > MAX_INSTALLED_FILES
    {
        return Err(ToolboxError::BadPackageMetadata);
    }
    let mut previous: Option<&str> = None;
    for file in &metadata.files {
        if validate_relative_package_path(&file.path).is_err()
            || !crate::checksum::is_valid_sha256(&file.sha256)
            || file.path == INSTALLED_METADATA_FILENAME
            || previous.is_some_and(|previous| previous >= file.path.as_str())
        {
            return Err(ToolboxError::BadPackageMetadata);
        }
        previous = Some(&file.path);
    }
    if !metadata
        .files
        .iter()
        .any(|file| file.path == metadata.entrypoint)
    {
        return Err(ToolboxError::BadPackageMetadata);
    }
    validate_source_reference(&metadata.source)?;
    Ok(Some(metadata))
}

fn collect_installed_files(root: &Path) -> Result<Vec<InstalledFileMetadata>, String> {
    let mut files = Vec::new();
    let mut total_bytes = 0_u64;
    collect_installed_files_recursive(root, root, &mut files, &mut total_bytes)?;
    files.sort_by(|left, right| left.path.cmp(&right.path));
    if files.is_empty() {
        return Err("package contains no regular files".to_owned());
    }
    Ok(files)
}

fn collect_installed_files_recursive(
    root: &Path,
    directory: &Path,
    files: &mut Vec<InstalledFileMetadata>,
    total_bytes: &mut u64,
) -> Result<(), String> {
    let entries = fs::read_dir(directory).map_err(|error| error.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let _file_name = entry
            .file_name()
            .into_string()
            .map_err(|_| "installed package contains a non-UTF-8 path".to_owned())?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "installed package contains a symbolic link at {path:?}"
            ));
        }

        let relative = path.strip_prefix(root).map_err(|error| error.to_string())?;
        let relative = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if metadata.is_file() && relative == INSTALLED_METADATA_FILENAME {
            continue;
        }
        validate_relative_package_path(&relative).map_err(|error| error.to_string())?;

        if metadata.is_dir() {
            collect_installed_files_recursive(root, &path, files, total_bytes)?;
        } else if metadata.is_file() {
            if files.len() >= MAX_INSTALLED_FILES {
                return Err(format!(
                    "package contains more than {MAX_INSTALLED_FILES} files"
                ));
            }
            *total_bytes = total_bytes
                .checked_add(metadata.len())
                .filter(|total| *total <= MAX_INSTALLED_BYTES)
                .ok_or_else(|| "installed package exceeds the 1 GiB file-size limit".to_owned())?;
            let sha256 = sha256_file(&path).map_err(|error| error.to_string())?;
            files.push(InstalledFileMetadata {
                path: relative,
                sha256,
            });
        } else {
            return Err(format!(
                "installed package contains a special file at {path:?}"
            ));
        }
    }
    Ok(())
}

fn verify_installed_package_files(
    root: &Path,
    expected: &[InstalledFileMetadata],
) -> VerificationStatus {
    let actual = match collect_installed_files(root) {
        Ok(files) => files,
        Err(reason) => return VerificationStatus::Unverifiable(reason),
    };
    let actual: BTreeMap<&str, &str> = actual
        .iter()
        .map(|file| (file.path.as_str(), file.sha256.as_str()))
        .collect();

    for expected_file in expected {
        let Some(actual_sha256) = actual.get(expected_file.path.as_str()) else {
            return VerificationStatus::MissingFile;
        };
        if !actual_sha256.eq_ignore_ascii_case(expected_file.sha256.as_str()) {
            return VerificationStatus::Mismatch {
                expected: format!("{} ({})", expected_file.sha256, expected_file.path),
                actual: format!("{} ({})", actual_sha256, expected_file.path),
            };
        }
    }

    for actual_path in actual.keys() {
        if !expected
            .iter()
            .any(|file| file.path.as_str() == *actual_path)
        {
            return VerificationStatus::Mismatch {
                expected: "no additional files".to_owned(),
                actual: (*actual_path).to_owned(),
            };
        }
    }

    VerificationStatus::Verified
}

fn validate_source_reference(source: &PackageSource) -> Result<(), ToolboxError> {
    match source {
        PackageSource::Official { repository } | PackageSource::Unverified { repository } => {
            let mut parts = repository.split('/');
            let safe_component = |component: &str| {
                !component.is_empty()
                    && component != "."
                    && component != ".."
                    && component.len() <= 100
                    && component
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
            };
            if matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(owner), Some(name), None) if safe_component(owner) && safe_component(name)
            ) {
                Ok(())
            } else {
                Err(ToolboxError::BadPackageMetadata)
            }
        }
    }
}

fn installed_package_matches(
    package: &Package,
    artifact: &PackageArtifact,
    selected_platform: &str,
) -> Result<bool, ToolboxError> {
    if let Some(metadata) = read_package_metadata(&package.name, &package.version)? {
        let root = tools_root()?.join(&package.name).join(&package.version);
        let files_are_intact = matches!(
            verify_installed_package_files(&root, &metadata.files),
            VerificationStatus::Verified
        );
        return Ok(metadata.source == package.source
            && metadata
                .artifact_sha256
                .eq_ignore_ascii_case(&artifact.sha256)
            && metadata.format == artifact.format
            && metadata.runtime == package.entrypoint.runtime
            && metadata.entrypoint == package.entrypoint.path
            && metadata.platform == selected_platform
            && files_are_intact);
    }

    Ok(matches!(&package.source, PackageSource::Official { .. })
        && artifact.format == PackageFormat::Binary
        && installed_entrypoint_exists(&package.name, &package.version)?)
}

fn installed_entrypoint_exists(name: &str, version: &str) -> Result<bool, ToolboxError> {
    if let Some(metadata) = read_package_metadata(name, version)? {
        let root = tools_root()?.join(name).join(version);
        return Ok(validate_entrypoint(&root, &metadata.entrypoint).is_ok());
    }
    let path = tool_binary_path(name, version)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(!metadata.file_type().is_symlink() && metadata.is_file()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn prune_old_versions(tool_directory: &Path, keep: &str) {
    let Ok(entries) = fs::read_dir(tool_directory) else {
        return;
    };

    for entry in entries.flatten() {
        if entry.file_name().to_str() != Some(keep) {
            let path = entry.path();
            if fs::symlink_metadata(&path)
                .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
            {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
}

fn install_locked(
    entry: &ToolEntry,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    let package = Package::from_legacy(entry)?;
    install_package_locked(&package, progress)
}

pub fn install_by_name(
    registry_url: &str,
    name: &str,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    validate_tool_name(name)?;

    let registry = fetch_registry(registry_url)?;
    let entry = registry
        .find(name)
        .ok_or_else(|| ToolboxError::UnknownTool(name.to_owned()))?;

    install(entry, progress)
}

pub fn update_by_name(
    registry_url: &str,
    name: &str,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<UpdateOutcome, ToolboxError> {
    validate_tool_name(name)?;
    let registry = fetch_registry(registry_url)?;
    let entry = registry
        .find(name)
        .ok_or_else(|| ToolboxError::UnknownTool(name.to_owned()))?;

    let _lock =
        try_tool_lock(name, true)?.ok_or_else(|| ToolboxError::ToolBusy(name.to_owned()))?;
    let installed = read_installed()?;
    let current_version = installed
        .get(name)
        .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;

    let entrypoint_exists = installed_entrypoint_exists(name, current_version)?;
    let newer = is_newer_version(current_version, &entry.version)?;
    let same = is_same_version(current_version, &entry.version)?;
    if !newer && (!same || entrypoint_exists) {
        return Ok(UpdateOutcome::UpToDate);
    }

    match install_locked(entry, progress)? {
        InstallOutcome::Installed => Ok(UpdateOutcome::Updated),
        InstallOutcome::AlreadyInstalled => Ok(UpdateOutcome::UpToDate),
    }
}

pub fn check_update_by_name(
    registry_url: &str,
    name: &str,
) -> Result<UpdateCheckStatus, ToolboxError> {
    validate_tool_name(name)?;

    let installed = read_installed()?;
    let current_version = installed
        .get(name)
        .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;

    let registry = fetch_registry(registry_url)?;

    check_installed_version(registry.find(name), current_version)
}

pub fn check_updates(registry_url: &str) -> Result<Vec<ToolUpdateCheck>, ToolboxError> {
    let registry = fetch_registry(registry_url)?;
    let installed = read_installed()?;

    let mut checks = Vec::with_capacity(installed.len());

    for (name, current_version) in &installed {
        let status = check_installed_version(registry.find(name), current_version)?;

        checks.push(ToolUpdateCheck {
            name: name.clone(),
            status,
        });
    }

    Ok(checks)
}

fn check_installed_version(
    entry: Option<&ToolEntry>,
    installed_version: &str,
) -> Result<UpdateCheckStatus, ToolboxError> {
    let Some(entry) = entry else {
        return Ok(UpdateCheckStatus::NotInRegistry {
            installed_version: installed_version.to_owned(),
        });
    };

    if is_newer_version(installed_version, &entry.version)? {
        Ok(UpdateCheckStatus::Available {
            installed_version: installed_version.to_owned(),
            available_version: entry.version.clone(),
        })
    } else {
        Ok(UpdateCheckStatus::UpToDate {
            version: installed_version.to_owned(),
        })
    }
}

pub fn update_all(
    registry_url: &str,
    mut progress: impl FnMut(&str, u64, Option<u64>),
) -> Result<UpdateReport, ToolboxError> {
    let installed_snapshot = read_installed()?;
    if installed_snapshot.is_empty() {
        return Ok(UpdateReport::default());
    }

    let registry = fetch_registry(registry_url)?;
    let mut report = UpdateReport::default();

    for name in installed_snapshot.keys() {
        let Some(entry) = registry.find(name) else {
            report.not_in_registry.push(name.clone());
            continue;
        };

        let _lock = match try_tool_lock(name, true)? {
            Some(lock) => lock,
            None => {
                report.skipped_busy.push(name.clone());
                continue;
            }
        };

        let current_installed = read_installed()?;
        let Some(current_version) = current_installed.get(name) else {
            report.no_longer_installed.push(name.clone());
            continue;
        };

        let entrypoint_exists = installed_entrypoint_exists(name, current_version)?;
        let newer = is_newer_version(current_version, &entry.version)?;
        let same = is_same_version(current_version, &entry.version)?;
        if !newer && (!same || entrypoint_exists) {
            report.up_to_date.push(name.clone());
            continue;
        }

        match install_locked(entry, |downloaded, total| {
            progress(name, downloaded, total);
        }) {
            Ok(InstallOutcome::Installed) => report.updated.push(name.clone()),
            Ok(InstallOutcome::AlreadyInstalled) => report.up_to_date.push(name.clone()),
            Err(ToolboxError::StoreBusy) => report.skipped_busy.push(name.clone()),
            Err(error) => report.failed.push(UpdateFailure {
                name: name.clone(),
                error,
            }),
        }
    }

    Ok(report)
}

fn is_newer_version(current: &str, available: &str) -> Result<bool, ToolboxError> {
    let current = Version::parse(current).map_err(|_| ToolboxError::BadInstalled)?;
    let available = Version::parse(available).map_err(|_| ToolboxError::BadRegistry)?;
    Ok(available > current)
}

fn is_same_version(current: &str, available: &str) -> Result<bool, ToolboxError> {
    let current = Version::parse(current).map_err(|_| ToolboxError::BadInstalled)?;
    let available = Version::parse(available).map_err(|_| ToolboxError::BadRegistry)?;
    Ok(current == available)
}

pub fn list(registry_url: &str) -> Result<Vec<ToolStatus>, ToolboxError> {
    let registry = fetch_registry(registry_url)?;
    let installed = read_installed()?;

    let mut statuses: Vec<ToolStatus> = registry
        .tools
        .into_iter()
        .map(|tool| ToolStatus {
            installed_version: installed.get(&tool.name).cloned(),
            name: tool.name,
            description: tool.description,
            available_version: tool.version,
        })
        .collect();

    for (name, version) in &installed {
        if !statuses.iter().any(|status| &status.name == name) {
            statuses.push(ToolStatus {
                name: name.clone(),
                description: "(no longer in the registry)".to_owned(),
                available_version: "-".to_owned(),
                installed_version: Some(version.clone()),
            });
        }
    }

    Ok(statuses)
}

pub fn search_official(registry_url: &str, query: &str) -> Result<Vec<ToolStatus>, ToolboxError> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() || query.len() > 200 || query.chars().any(char::is_control) {
        return Err(ToolboxError::InvalidManifest(
            "search query must contain 1 to 200 characters".to_owned(),
        ));
    }
    let registry = fetch_registry(registry_url)?;
    let installed = read_installed()?;
    let mut results: Vec<_> = registry
        .tools
        .into_iter()
        .filter(|tool| {
            tool.name.to_ascii_lowercase().contains(&query)
                || tool.description.to_ascii_lowercase().contains(&query)
        })
        .map(|tool| ToolStatus {
            installed_version: installed.get(&tool.name).cloned(),
            name: tool.name,
            description: tool.description,
            available_version: tool.version,
        })
        .collect();
    results.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(results)
}

pub fn search_community_packages(query: &str) -> Result<Vec<CommunitySearchResult>, ToolboxError> {
    search_community(query)
}

pub fn package_info(registry_url: &str, name: &str) -> Result<Package, ToolboxError> {
    validate_tool_name(name)?;
    let registry = fetch_registry(registry_url)?;
    let entry = registry
        .find(name)
        .ok_or_else(|| ToolboxError::UnknownTool(name.to_owned()))?;
    Package::from_legacy(entry)
}

pub fn community_info(reference: &str) -> Result<Package, ToolboxError> {
    community_package_info(reference)
}

pub fn sync(registry_url: &str) -> Result<usize, ToolboxError> {
    let registry = sync_registry(registry_url)?;
    Ok(registry.tools.len())
}

pub fn verify_installed(
    registry_url: &str,
    name: Option<&str>,
) -> Result<Vec<VerificationResult>, ToolboxError> {
    if let Some(name) = name {
        validate_tool_name(name)?;
    }

    let installed = read_installed()?;
    let selected: BTreeMap<String, String> = match name {
        Some(name) => {
            let version = installed
                .get(name)
                .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;
            BTreeMap::from([(name.to_owned(), version.clone())])
        }
        None => installed,
    };

    let mut needs_legacy_registry = false;
    for (package_name, version) in &selected {
        if read_package_metadata(package_name, version)?.is_none() {
            needs_legacy_registry = true;
            break;
        }
    }
    let registry = if needs_legacy_registry {
        fetch_registry(registry_url).ok()
    } else {
        None
    };
    let mut results = Vec::with_capacity(selected.len());

    for (package_name, version) in selected {
        if let Some(metadata) = read_package_metadata(&package_name, &version)? {
            let root = tools_root()?.join(&package_name).join(&version);
            let status = verify_installed_package_files(&root, &metadata.files);
            results.push(VerificationResult {
                name: package_name,
                version,
                trust: Some(metadata.source.trust()),
                status,
            });
            continue;
        }

        let Some(entry) = registry
            .as_ref()
            .and_then(|registry| registry.find(&package_name))
            .filter(|entry| entry.version == version)
        else {
            results.push(VerificationResult {
                name: package_name,
                version,
                trust: None,
                status: VerificationStatus::Unverifiable(
                    "no installed checksum metadata or matching schema-1 registry entry".to_owned(),
                ),
            });
            continue;
        };
        let asset = match current_platform_asset(entry) {
            Ok(asset) => asset,
            Err(_) => {
                results.push(VerificationResult {
                    name: package_name,
                    version,
                    trust: Some(TrustTier::Official),
                    status: VerificationStatus::Unverifiable(
                        "the installed platform is not present in the registry".to_owned(),
                    ),
                });
                continue;
            }
        };
        let path = tool_binary_path(&package_name, &version)?;
        let status = match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                VerificationStatus::MissingFile
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                VerificationStatus::MissingFile
            }
            Err(error) => VerificationStatus::Unverifiable(error.to_string()),
            Ok(_) => match sha256_file(&path) {
                Ok(actual) if actual.eq_ignore_ascii_case(&asset.sha256) => {
                    VerificationStatus::Verified
                }
                Ok(actual) => VerificationStatus::Mismatch {
                    expected: asset.sha256.clone(),
                    actual,
                },
                Err(error) => VerificationStatus::Unverifiable(error.to_string()),
            },
        };
        results.push(VerificationResult {
            name: package_name,
            version,
            trust: Some(TrustTier::Official),
            status,
        });
    }

    Ok(results)
}

pub fn clean() -> Result<usize, ToolboxError> {
    clean_store()
}

fn check_required_runtimes() -> Result<BTreeMap<String, bool>, ToolboxError> {
    let mut required = BTreeMap::<String, PackageRuntime>::new();
    for (name, version) in read_installed()? {
        if let Some(metadata) = read_package_metadata(&name, &version)?
            && metadata.runtime != PackageRuntime::Native
        {
            required.insert(metadata.runtime.to_string(), metadata.runtime);
        }
    }

    Ok(required
        .into_iter()
        .map(|(name, runtime)| {
            let available = runtime_candidates(runtime)
                .iter()
                .any(|candidate| executable_on_path(candidate));
            (name, available)
        })
        .collect())
}

fn runtime_candidates(runtime: PackageRuntime) -> &'static [&'static str] {
    match (runtime, cfg!(windows)) {
        (PackageRuntime::Python, true) => &["python.exe", "python3.exe", "py.exe"],
        (PackageRuntime::Python, false) => &["python3"],
        (PackageRuntime::Node, true) => &["node.exe"],
        (PackageRuntime::Node, false) => &["node"],
        (PackageRuntime::Bash, true) => &["bash.exe"],
        (PackageRuntime::Bash, false) => &["bash"],
        (PackageRuntime::Native, _) => &[],
    }
}

fn executable_on_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|directory| {
        let candidate = directory.join(name);
        fs::metadata(candidate).is_ok_and(|metadata| metadata.is_file())
    })
}

pub fn doctor(registry_url: &str) -> DoctorReport {
    let mut report = DoctorReport::default();

    match check_store_writable() {
        Ok(()) => report.checks.push(DoctorCheck {
            name: "store".to_owned(),
            ok: true,
            detail: "data directory exists and is writable".to_owned(),
        }),
        Err(error) => report.checks.push(DoctorCheck {
            name: "store".to_owned(),
            ok: false,
            detail: error.to_string(),
        }),
    }

    report.checks.push(DoctorCheck {
        name: "platform".to_owned(),
        ok: true,
        detail: format!("{:?}", platform_key()),
    });

    match check_required_runtimes() {
        Ok(runtimes) if runtimes.is_empty() => report.checks.push(DoctorCheck {
            name: "runtimes".to_owned(),
            ok: true,
            detail: "no installed script packages require an external runtime".to_owned(),
        }),
        Ok(runtimes) => {
            for (runtime, available) in runtimes {
                report.checks.push(DoctorCheck {
                    name: format!("runtime: {runtime}"),
                    ok: available,
                    detail: if available {
                        format!("{runtime} was found on PATH")
                    } else {
                        format!(
                            "{runtime} is required by an installed package but was not found on PATH"
                        )
                    },
                });
            }
        }
        Err(error) => report.checks.push(DoctorCheck {
            name: "runtimes".to_owned(),
            ok: false,
            detail: error.to_string(),
        }),
    }

    match sync_registry(registry_url) {
        Ok(registry) => report.checks.push(DoctorCheck {
            name: "official registry".to_owned(),
            ok: true,
            detail: format!(
                "connected, signature verified, and cache refreshed ({} packages)",
                registry.tools.len()
            ),
        }),
        Err(sync_error) => {
            let cached = fetch_registry(registry_url).is_ok();
            report.checks.push(DoctorCheck {
                name: "official registry".to_owned(),
                ok: cached,
                detail: if cached {
                    format!(
                        "live sync failed ({sync_error}); a previously verified cache is usable"
                    )
                } else {
                    format!(
                        "registry unavailable and no verified cache could be loaded ({sync_error})"
                    )
                },
            });
        }
    }

    report
}

pub fn run(name: &str, args: &[OsString]) -> Result<i32, ToolboxError> {
    validate_tool_name(name)?;
    let _lock =
        try_tool_lock(name, false)?.ok_or_else(|| ToolboxError::ToolBusy(name.to_owned()))?;

    let installed = read_installed()?;
    let version = installed
        .get(name)
        .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;
    let version_directory = tools_root()?.join(name).join(version);

    let binary = match read_package_metadata(name, version)? {
        Some(metadata) => {
            if metadata.runtime != PackageRuntime::Native {
                return Err(ToolboxError::UnsupportedRuntime(
                    metadata.runtime.to_string(),
                ));
            }
            validate_entrypoint(&version_directory, &metadata.entrypoint)?
        }
        None => {
            let path = tool_binary_path(name, version)?;
            match fs::symlink_metadata(&path) {
                Ok(metadata) if !metadata.file_type().is_symlink() && metadata.is_file() => path,
                Ok(_) => return Err(ToolboxError::NotInstalled(name.to_owned())),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(ToolboxError::NotInstalled(name.to_owned()));
                }
                Err(error) => return Err(error.into()),
            }
        }
    };

    let status = Command::new(binary)
        .args(args)
        .status()
        .map_err(ToolboxError::Spawn)?;

    Ok(exit_code(&status))
}

fn exit_code(status: &ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }

    1
}

pub fn remove(name: &str) -> Result<(), ToolboxError> {
    validate_tool_name(name)?;
    let _lock =
        try_tool_lock(name, true)?.ok_or_else(|| ToolboxError::ToolBusy(name.to_owned()))?;

    let installed = read_installed()?;
    let was_listed = installed.contains_key(name);

    let store = store_root()?;
    let tools = tools_root()?;
    for directory in [&store, &tools] {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(ToolboxError::BadInstalled);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    let tool_directory = tools.join(name);
    let has_directory = path_exists_no_follow(&tool_directory)?;

    if !was_listed && !has_directory {
        return Err(ToolboxError::NotInstalled(name.to_owned()));
    }

    if was_listed {
        let metadata_lock = try_metadata_lock()?.ok_or(ToolboxError::StoreBusy)?;
        if has_directory {
            let metadata = fs::symlink_metadata(&tool_directory)?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(ToolboxError::BadInstalled);
            }
            fs::remove_dir_all(&tool_directory)?;
        }
        update_installed(&metadata_lock, name, None)?;
    } else if has_directory {
        let metadata = fs::symlink_metadata(&tool_directory)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(ToolboxError::BadInstalled);
        }
        fs::remove_dir_all(&tool_directory)?;
    }

    Ok(())
}
