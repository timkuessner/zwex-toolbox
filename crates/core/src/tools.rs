use std::fs;
use std::path::Path;
use std::process::{Command, ExitStatus};

use crate::download::download_verified;
use crate::error::ToolboxError;
use crate::platform::make_executable;
use crate::registry::{
    ToolEntry, current_platform_asset, fetch_registry, validate_entry, validate_tool_name,
};
use crate::store::{
    prepare_directory, read_installed, store_root, tool_binary_path, tools_root, write_installed,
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

pub fn install(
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

    if let Err(error) = make_executable(&temporary_path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }

    if let Err(error) = replace_file(&temporary_path, &destination) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }

    let mut updated = read_installed()?;
    updated.insert(entry.name.clone(), entry.version.clone());
    write_installed(&updated)?;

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

pub fn run(name: &str, args: &[String]) -> Result<i32, ToolboxError> {
    validate_tool_name(name)?;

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

    let mut installed = read_installed()?;
    let was_listed = installed.remove(name).is_some();

    let tool_directory = tools_root()?.join(name);
    let has_directory = tool_directory.exists();

    if !was_listed && !has_directory {
        return Err(ToolboxError::NotInstalled(name.to_owned()));
    }

    if was_listed {
        write_installed(&installed)?;
    }
    if has_directory {
        fs::remove_dir_all(tool_directory)?;
    }

    Ok(())
}
