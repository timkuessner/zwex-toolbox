use semver::Version;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::{Command, ExitStatus};

use crate::download::download_verified;
use crate::error::ToolboxError;
use crate::locks::{try_metadata_lock, try_tool_lock};
use crate::platform::make_executable;
use crate::registry::{
    ToolEntry, current_platform_asset, fetch_registry, validate_entry, validate_tool_name,
};
use crate::store::{
    prepare_directory, read_installed, store_root, tool_binary_path, tools_root, update_installed,
};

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

pub fn install(
    entry: &ToolEntry,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    validate_entry(entry)?;
    let _lock = try_tool_lock(&entry.name, true)?
        .ok_or_else(|| ToolboxError::ToolBusy(entry.name.clone()))?;

    install_locked(entry, progress)
}

fn install_locked(
    entry: &ToolEntry,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    validate_entry(entry)?;

    let installed = read_installed()?;
    if installed.get(&entry.name).map(String::as_str) == Some(entry.version.as_str()) {
        let existing = tool_binary_path(&entry.name, &entry.version)?;
        if existing.is_file() {
            return Ok(InstallOutcome::AlreadyInstalled);
        }
    }

    let asset = current_platform_asset(entry)?;
    let download_url = format!(
        "https://github.com/{}/releases/download/v{}/{}",
        entry.repo, entry.version, asset.file
    );

    let root = store_root()?;
    prepare_directory(&root)?;
    let tools_directory = tools_root()?;
    prepare_directory(&tools_directory)?;
    let tool_directory = tools_directory.join(&entry.name);
    prepare_directory(&tool_directory)?;
    let version_dir = tool_directory.join(&entry.version);
    prepare_directory(&version_dir)?;

    let binary_name = if cfg!(windows) {
        format!("{}.exe", entry.name)
    } else {
        entry.name.clone()
    };
    let destination = version_dir.join(&binary_name);

    let temporary_path = download_verified(
        &download_url,
        &version_dir,
        &binary_name,
        &asset.sha256,
        progress,
    )?;

    let metadata_lock = match try_metadata_lock()? {
        Some(lock) => lock,
        None => {
            let _ = fs::remove_file(&temporary_path);
            return Err(ToolboxError::StoreBusy);
        }
    };

    if let Err(error) = make_executable(&temporary_path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }

    if let Err(error) = replace_file(&temporary_path, &destination) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }

    update_installed(&metadata_lock, &entry.name, Some(&entry.version))?;
    drop(metadata_lock);
    prune_old_versions(&tool_directory, &entry.version);

    Ok(InstallOutcome::Installed)
}

fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(source, destination)
}

fn prune_old_versions(tool_directory: &Path, keep: &str) {
    let Ok(entries) = fs::read_dir(tool_directory) else {
        return;
    };

    for entry in entries.flatten() {
        if entry.file_name().to_str() != Some(keep) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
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

    let binary_exists = tool_binary_path(name, current_version)?.is_file();
    let newer = is_newer_version(current_version, &entry.version)?;
    let same = is_same_version(current_version, &entry.version)?;
    if !newer && (!same || binary_exists) {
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

        let binary_exists = tool_binary_path(name, current_version)?.is_file();
        let newer = is_newer_version(current_version, &entry.version)?;
        let same = is_same_version(current_version, &entry.version)?;
        if !newer && (!same || binary_exists) {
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
    Ok(available == current)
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

pub fn run(name: &str, args: &[OsString]) -> Result<i32, ToolboxError> {
    validate_tool_name(name)?;
    let _lock =
        try_tool_lock(name, false)?.ok_or_else(|| ToolboxError::ToolBusy(name.to_owned()))?;

    let installed = read_installed()?;
    let version = installed
        .get(name)
        .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;
    let binary = tool_binary_path(name, version)?;

    if !binary.is_file() {
        return Err(ToolboxError::NotInstalled(name.to_owned()));
    }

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

    let tool_directory = tools_root()?.join(name);
    let has_directory = tool_directory.exists();

    if !was_listed && !has_directory {
        return Err(ToolboxError::NotInstalled(name.to_owned()));
    }

    if was_listed {
        let metadata_lock = try_metadata_lock()?.ok_or(ToolboxError::StoreBusy)?;
        if has_directory {
            fs::remove_dir_all(&tool_directory)?;
        }
        update_installed(&metadata_lock, name, None)?;
    } else if has_directory {
        fs::remove_dir_all(&tool_directory)?;
    }

    Ok(())
}
