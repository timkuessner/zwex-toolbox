use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{self, AtomicU64};

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::archive::extract_archive;
use crate::checksum::{is_valid_sha256, sha256_file};
use crate::community::{
    fetch_head_manifest, fetch_tagged_manifest, resolve_community_package, search_community,
    valid_search_query,
};
use crate::download::download_verified;
use crate::error::ToolboxError;
use crate::locks::{try_metadata_lock, try_tool_lock};
use crate::package::{
    INSTALLED_METADATA_FILENAME, Package, PackageArtifact, PackageFormat, PackageHook,
    PackageManifest, PackageRuntime, PackageSource, TrustTier, effective_entrypoint,
    validate_relative_package_path, validate_repository,
};
use crate::platform::{make_directory_private, make_executable, platform_key};
use crate::registry::{Registry, cached_registry, fetch_registry, validate_tool_name};
use crate::runtime::{
    configure_python_command, ensure_python_available, prepare_python_environment,
    python_environment_executable, python_environment_exists, validate_python_requirements_file,
};
use crate::store::{
    prepare_directory, read_installed, store_root, temp_root, tools_root, update_installed,
    write_atomic,
};

const INSTALLED_METADATA_SCHEMA: u32 = 1;
const MAX_INSTALLED_METADATA_BYTES: u64 = 16 * 1024 * 1024;
const MAX_INSTALLED_FILES: usize = 10_000;
const MAX_INSTALLED_BYTES: u64 = 1024 * 1024 * 1024;
const DATA_DIRNAME: &str = "data";
pub const COMMUNITY_LIST_LIMIT: usize = 20;
const COMMUNITY_SEARCH_LIMIT: usize = 60;
static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct ToolInfo {
    pub repository: String,
    pub name: String,
    pub trust: Option<TrustTier>,
    pub latest_version: Option<String>,
    pub installed_version: Option<String>,
    pub description: String,
}

#[derive(Debug)]
pub struct ToolListing {
    pub tools: Vec<ToolInfo>,
    pub community_error: Option<ToolboxError>,
}

#[derive(Debug, Clone)]
pub struct InstalledTool {
    pub name: String,
    pub version: String,
    pub source: PackageSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallPlan {
    Install,
    Update { from: String },
    Reinstall,
    UpToDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed,
    Updated { from: String },
    Reinstalled,
    UpToDate,
}

#[derive(Debug)]
pub struct ToolUpdateCheck {
    pub name: String,
    pub installed_version: String,
    pub status: ToolUpdateStatus,
}

#[derive(Debug)]
pub enum ToolUpdateStatus {
    Available(Box<Package>),
    UpToDate,
    NotInRegistry,
    Failed(ToolboxError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledPackageMetadata {
    schema: u32,
    manifest: PackageManifest,
    source: PackageSource,
    platform: String,
    files: Vec<InstalledFileMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledFileMetadata {
    path: String,
    sha256: String,
}

struct InstalledEntry {
    version: String,
    metadata: Option<InstalledPackageMetadata>,
}

#[derive(Clone, Copy)]
enum HookKind {
    PostInstall,
    PreRemove,
}

impl HookKind {
    fn name(self) -> &'static str {
        match self {
            Self::PostInstall => "post_install",
            Self::PreRemove => "pre_remove",
        }
    }

    fn select(self, manifest: &PackageManifest) -> Option<&PackageHook> {
        let hooks = manifest.hooks.as_ref()?;
        match self {
            Self::PostInstall => hooks.post_install.as_ref(),
            Self::PreRemove => hooks.pre_remove.as_ref(),
        }
    }
}

pub fn list_available(registry_url: &str) -> Result<ToolListing, ToolboxError> {
    let registry = fetch_registry(registry_url)?;
    let installed = installed_entries()?;
    let mut tools = official_tools(&registry, &installed, |_| true);
    let community_error = match search_community(None, COMMUNITY_LIST_LIMIT) {
        Ok(packages) => {
            push_community(&mut tools, &registry, &packages, &installed);
            None
        }
        Err(error) => Some(error),
    };
    Ok(ToolListing {
        tools,
        community_error,
    })
}

pub fn search_tools(registry_url: &str, query: &str) -> Result<ToolListing, ToolboxError> {
    if !valid_search_query(query) {
        return Err(ToolboxError::InvalidSearchQuery);
    }
    let needle = query.trim().to_lowercase();
    let registry = fetch_registry(registry_url)?;
    let installed = installed_entries()?;
    let mut tools = official_tools(&registry, &installed, |package| {
        package.name().to_lowercase().contains(&needle)
            || package.description().to_lowercase().contains(&needle)
    });
    let community_error = match search_community(Some(query.trim()), COMMUNITY_SEARCH_LIMIT) {
        Ok(packages) => {
            push_community(&mut tools, &registry, &packages, &installed);
            None
        }
        Err(error) => Some(error),
    };
    Ok(ToolListing {
        tools,
        community_error,
    })
}

pub fn list_installed(registry_url: &str) -> Result<Vec<ToolInfo>, ToolboxError> {
    let installed = installed_entries()?;
    if installed.is_empty() {
        return Ok(Vec::new());
    }
    let needs_registry = installed.values().any(|entry| {
        matches!(
            entry.metadata.as_ref().map(|metadata| &metadata.source),
            Some(PackageSource::Official { .. })
        )
    });
    let registry = if needs_registry {
        fetch_registry(registry_url).ok()
    } else {
        None
    };

    let mut tools = Vec::new();
    for (name, entry) in installed {
        let Some(metadata) = entry.metadata else {
            tools.push(ToolInfo {
                repository: "-".to_owned(),
                name,
                trust: None,
                latest_version: None,
                installed_version: Some(entry.version),
                description: "(installed metadata missing or invalid; reinstall this tool)"
                    .to_owned(),
            });
            continue;
        };
        let latest_version = match &metadata.source {
            PackageSource::Official { repository } => registry
                .as_ref()
                .and_then(|registry| registry.find_by_repository(repository))
                .filter(|entry| entry.manifest.name == name)
                .map(|entry| entry.manifest.version.clone()),
            PackageSource::Unverified { repository } => fetch_head_manifest(repository)
                .ok()
                .filter(|package| package.name() == name)
                .map(|package| package.manifest.version),
        };
        tools.push(ToolInfo {
            repository: metadata.source.repository().to_owned(),
            name,
            trust: Some(metadata.source.trust()),
            latest_version,
            installed_version: Some(entry.version),
            description: metadata.manifest.description,
        });
    }
    Ok(tools)
}

pub fn installed_tools() -> Result<Vec<InstalledTool>, ToolboxError> {
    Ok(installed_entries()?
        .into_iter()
        .filter_map(|(name, entry)| {
            Some(InstalledTool {
                name,
                version: entry.version,
                source: entry.metadata?.source,
            })
        })
        .collect())
}

fn official_tools(
    registry: &Registry,
    installed: &BTreeMap<String, InstalledEntry>,
    filter: impl Fn(&Package) -> bool,
) -> Vec<ToolInfo> {
    let mut tools: Vec<ToolInfo> = registry
        .packages
        .iter()
        .filter_map(|entry| entry.to_package().ok())
        .filter(|package| filter(package))
        .map(|package| tool_info(&package, installed))
        .collect();
    tools.sort_by(|left, right| left.name.cmp(&right.name));
    tools
}

fn push_community(
    tools: &mut Vec<ToolInfo>,
    registry: &Registry,
    packages: &[Package],
    installed: &BTreeMap<String, InstalledEntry>,
) {
    for package in packages {
        if registry.find_by_repository(package.repository()).is_none() {
            tools.push(tool_info(package, installed));
        }
    }
}

fn tool_info(package: &Package, installed: &BTreeMap<String, InstalledEntry>) -> ToolInfo {
    ToolInfo {
        repository: package.repository().to_owned(),
        name: package.name().to_owned(),
        trust: Some(package.trust()),
        latest_version: Some(package.version().to_owned()),
        installed_version: installed
            .get(package.name())
            .filter(|entry| {
                entry.metadata.as_ref().is_some_and(|metadata| {
                    same_repository(metadata.source.repository(), package.repository())
                })
            })
            .map(|entry| entry.version.clone()),
        description: package.description().to_owned(),
    }
}

pub fn resolve_package(registry_url: &str, reference: &str) -> Result<Package, ToolboxError> {
    let reference = reference.trim();
    if reference.contains('/') {
        validate_repository(reference)?;
        let registry = fetch_registry(registry_url)?;
        return match registry.find_by_repository(reference) {
            Some(entry) => entry.to_package(),
            None => {
                let package = resolve_community_package(reference)?;
                if registry.find_by_name(package.name()).is_some() {
                    return Err(ToolboxError::ReservedName(package.name().to_owned()));
                }
                Ok(package)
            }
        };
    }

    validate_tool_name(reference)?;
    let registry = fetch_registry(registry_url)?;
    if let Some(entry) = registry.find_by_name(reference) {
        return entry.to_package();
    }
    if let Ok(tool) = installed_tool(reference)
        && let PackageSource::Unverified { repository } = &tool.source
    {
        return resolve_community_package(repository);
    }
    Err(ToolboxError::UnknownTool(reference.to_owned()))
}

pub fn plan_install(package: &Package) -> Result<InstallPlan, ToolboxError> {
    let installed = read_installed()?;
    let Some(installed_version) = installed.get(package.name()) else {
        return Ok(InstallPlan::Install);
    };
    let metadata = read_package_metadata(package.name(), installed_version)?
        .ok_or(ToolboxError::BadPackageMetadata)?;
    if !same_repository(metadata.source.repository(), package.repository()) {
        return Err(ToolboxError::NameConflict {
            name: package.name().to_owned(),
            installed: metadata.source.repository().to_owned(),
            requested: package.repository().to_owned(),
        });
    }

    Ok(
        match compare_versions(package.version(), installed_version)? {
            Ordering::Greater => InstallPlan::Update {
                from: installed_version.clone(),
            },
            Ordering::Less => InstallPlan::UpToDate,
            Ordering::Equal => {
                let intact = metadata.manifest == package.manifest
                    && metadata.source == package.source
                    && check_integrity(package.name(), installed_version, &metadata).is_ok();
                if intact {
                    InstallPlan::UpToDate
                } else {
                    InstallPlan::Reinstall
                }
            }
        },
    )
}

pub fn install_package(
    package: &Package,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<InstallOutcome, ToolboxError> {
    let lock = try_tool_lock(package.name(), true)?
        .ok_or_else(|| ToolboxError::ToolBusy(package.name().to_owned()))?;

    let plan = plan_install(package)?;
    if plan == InstallPlan::UpToDate {
        return Ok(InstallOutcome::UpToDate);
    }

    if let Err(error) = verify_and_install(package, &plan, progress) {
        if plan == InstallPlan::Install {
            discard_failed_install(package.name());
            let _ = lock.delete();
        }
        return Err(error);
    }

    Ok(match plan {
        InstallPlan::Install => InstallOutcome::Installed,
        InstallPlan::Update { from } => InstallOutcome::Updated { from },
        InstallPlan::Reinstall => InstallOutcome::Reinstalled,
        InstallPlan::UpToDate => InstallOutcome::UpToDate,
    })
}

fn verify_and_install(
    package: &Package,
    plan: &InstallPlan,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<(), ToolboxError> {
    if let PackageSource::Official { repository } = &package.source {
        let published = fetch_tagged_manifest(repository, package.version())?;
        if published != package.manifest {
            return Err(ToolboxError::ManifestMismatch {
                repository: repository.clone(),
                version: package.version().to_owned(),
            });
        }
    }

    let previous = match plan {
        InstallPlan::Update { from } => Some(from.as_str()),
        _ => None,
    };
    install_locked(package, previous, progress)
}

fn discard_failed_install(name: &str) {
    let parents = [tools_root(), temp_root(), data_root()];
    for parent in parents.into_iter().flatten() {
        let _ = fs::remove_dir(parent.join(name));
    }
}

pub fn check_updates(
    registry_url: &str,
    name: Option<&str>,
) -> Result<Vec<ToolUpdateCheck>, ToolboxError> {
    let installed = read_installed()?;
    let selected: Vec<(String, String)> = match name {
        Some(name) => {
            validate_tool_name(name)?;
            let version = installed
                .get(name)
                .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?
                .clone();
            vec![(name.to_owned(), version)]
        }
        None => installed.into_iter().collect(),
    };
    if selected.is_empty() {
        return Ok(Vec::new());
    }

    let entries: Vec<_> = selected
        .into_iter()
        .map(|(name, version)| {
            let metadata = read_package_metadata(&name, &version);
            (name, version, metadata)
        })
        .collect();
    let needs_registry = entries.iter().any(|(_, _, metadata)| {
        matches!(metadata, Ok(Some(metadata)) if matches!(metadata.source, PackageSource::Official { .. }))
    });
    let registry = match fetch_registry(registry_url) {
        Ok(registry) => Some(registry),
        Err(error) if needs_registry => return Err(error),
        Err(_) => None,
    };

    Ok(entries
        .into_iter()
        .map(|(name, version, metadata)| {
            let status = match metadata {
                Err(error) => ToolUpdateStatus::Failed(error),
                Ok(None) => ToolUpdateStatus::Failed(ToolboxError::BadPackageMetadata),
                Ok(Some(metadata)) => {
                    check_one(registry.as_ref(), &name, &version, &metadata.source)
                }
            };
            ToolUpdateCheck {
                name,
                installed_version: version,
                status,
            }
        })
        .collect())
}

fn check_one(
    registry: Option<&Registry>,
    name: &str,
    version: &str,
    source: &PackageSource,
) -> ToolUpdateStatus {
    let official = registry
        .and_then(|registry| registry.find_by_repository(source.repository()))
        .filter(|entry| entry.manifest.name == name);
    let package = match (source, official) {
        (_, Some(entry)) => entry.to_package(),
        (PackageSource::Official { .. }, None) => return ToolUpdateStatus::NotInRegistry,
        (PackageSource::Unverified { repository }, None) => resolve_community_package(repository),
    };
    match package {
        Err(error) => ToolUpdateStatus::Failed(error),
        Ok(package) if package.name() != name => {
            ToolUpdateStatus::Failed(ToolboxError::InvalidManifest(format!(
                "{} now publishes a tool named {:?}",
                package.repository(),
                package.name()
            )))
        }
        Ok(package) => match compare_versions(package.version(), version) {
            Ok(Ordering::Greater) => ToolUpdateStatus::Available(Box::new(package)),
            Ok(_) => ToolUpdateStatus::UpToDate,
            Err(error) => ToolUpdateStatus::Failed(error),
        },
    }
}

fn install_locked(
    package: &Package,
    previous_version: Option<&str>,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<(), ToolboxError> {
    let manifest = &package.manifest;
    let (platform, artifact) = package.artifact_for_current_platform()?;
    if manifest.entrypoint.runtime == PackageRuntime::Python {
        ensure_python_available()?;
    }

    prepare_directory(&store_root()?)?;
    let temp_parent = temp_root()?;
    prepare_directory(&temp_parent)?;
    let temp_directory = temp_parent.join(&manifest.name);
    prepare_directory(&temp_directory)?;
    let tools_directory = tools_root()?;
    prepare_directory(&tools_directory)?;
    let tool_directory = tools_directory.join(&manifest.name);
    prepare_directory(&tool_directory)?;

    let stage = create_unique_directory(&temp_directory, "package-stage")?;
    if let Err(error) = stage_package(
        package,
        platform,
        artifact,
        &temp_directory,
        &stage,
        progress,
    ) {
        let _ = fs::remove_dir_all(&stage);
        return Err(error);
    }

    let destination = tool_directory.join(&manifest.version);
    let backup = match move_aside(&destination, &temp_directory) {
        Ok(backup) => backup,
        Err(error) => {
            let _ = fs::remove_dir_all(&stage);
            return Err(error);
        }
    };
    if let Err(error) = fs::rename(&stage, &destination) {
        let _ = fs::remove_dir_all(&stage);
        if let Some(backup) = &backup {
            fs::rename(backup, &destination).map_err(|_| ToolboxError::RollbackFailed {
                backup: backup.clone(),
            })?;
        }
        return Err(error.into());
    }

    if let Err(error) = activate_package(&destination, manifest, previous_version) {
        rollback_activation(&destination, backup.as_deref())?;
        return Err(error);
    }

    if let Some(backup) = backup {
        let _ = fs::remove_dir_all(backup);
    }
    prune_old_versions(&tool_directory, &manifest.version);
    let _ = fs::remove_dir(&temp_directory);
    Ok(())
}

fn stage_package(
    package: &Package,
    platform: &str,
    artifact: &PackageArtifact,
    temp_directory: &Path,
    stage: &Path,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<(), ToolboxError> {
    let artifact_path = download_verified(
        &artifact.url,
        temp_directory,
        &artifact.file,
        &artifact.sha256,
        progress,
    )?;
    let prepared = prepare_package_contents(&package.manifest, artifact, &artifact_path, stage);
    let _ = fs::remove_file(&artifact_path);
    prepared?;

    let files = collect_installed_files(stage).map_err(ToolboxError::Archive)?;
    let metadata = InstalledPackageMetadata {
        schema: INSTALLED_METADATA_SCHEMA,
        manifest: package.manifest.clone(),
        source: package.source.clone(),
        platform: platform.to_owned(),
        files,
    };
    validate_metadata(&metadata)?;
    let serialized =
        serde_json::to_vec_pretty(&metadata).map_err(|_| ToolboxError::BadPackageMetadata)?;
    write_atomic(&stage.join(INSTALLED_METADATA_FILENAME), &serialized)
}

fn activate_package(
    root: &Path,
    manifest: &PackageManifest,
    previous_version: Option<&str>,
) -> Result<(), ToolboxError> {
    if manifest.entrypoint.runtime == PackageRuntime::Python {
        prepare_python_environment(root, requirements_of(manifest))?;
    }
    run_hook(root, manifest, HookKind::PostInstall, previous_version)?;
    let lock = try_metadata_lock()?.ok_or(ToolboxError::StoreBusy)?;
    update_installed(&lock, &manifest.name, Some(&manifest.version))
}

fn prepare_package_contents(
    manifest: &PackageManifest,
    artifact: &PackageArtifact,
    artifact_path: &Path,
    stage: &Path,
) -> Result<(), ToolboxError> {
    let entrypoint = effective_entrypoint(manifest);
    match artifact.format {
        PackageFormat::Binary => {
            let relative = Path::new(&entrypoint);
            create_parent_directories(stage, relative)?;
            fs::rename(artifact_path, stage.join(relative))?;
        }
        PackageFormat::TarGz | PackageFormat::Zip => {
            extract_archive(artifact_path, artifact.format, stage)?;
        }
    }

    if path_exists_no_follow(&stage.join(INSTALLED_METADATA_FILENAME))? {
        return Err(ToolboxError::Archive(format!(
            "archive may not contain the reserved {INSTALLED_METADATA_FILENAME} file"
        )));
    }

    let entry = resolve_package_file(stage, &entrypoint)?;
    match manifest.entrypoint.runtime {
        PackageRuntime::Native => make_executable(&entry)?,
        PackageRuntime::Python => {
            if let Some(requirements) = requirements_of(manifest) {
                validate_python_requirements_file(stage, requirements)?;
            }
        }
    }
    for kind in [HookKind::PostInstall, HookKind::PreRemove] {
        if let Some(script) = kind
            .select(manifest)
            .and_then(|hook| hook.script.as_deref())
        {
            resolve_package_file(stage, script)?;
        }
    }
    Ok(())
}

pub fn installed_tool(name: &str) -> Result<InstalledTool, ToolboxError> {
    validate_tool_name(name)?;
    let installed = read_installed()?;
    let version = installed
        .get(name)
        .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;
    let metadata = read_package_metadata(name, version)?.ok_or(ToolboxError::BadPackageMetadata)?;
    Ok(InstalledTool {
        name: name.to_owned(),
        version: version.clone(),
        source: metadata.source,
    })
}

pub fn run(name: &str, args: &[OsString]) -> Result<i32, ToolboxError> {
    run_until(name, args, &atomic::AtomicBool::new(false))
}

pub fn run_until(
    name: &str,
    args: &[OsString],
    stop: &atomic::AtomicBool,
) -> Result<i32, ToolboxError> {
    validate_tool_name(name)?;
    if !read_installed()?.contains_key(name) {
        return Err(ToolboxError::NotInstalled(name.to_owned()));
    }
    let _lock =
        try_tool_lock(name, false)?.ok_or_else(|| ToolboxError::ToolBusy(name.to_owned()))?;
    let installed = read_installed()?;
    let version = installed
        .get(name)
        .ok_or_else(|| ToolboxError::NotInstalled(name.to_owned()))?;
    let metadata = read_package_metadata(name, version)?.ok_or(ToolboxError::BadPackageMetadata)?;
    check_integrity(name, version, &metadata)?;

    let root = package_root(name, version)?;
    let mut command = tool_command(&root, &metadata.manifest, None)?;

    let mut child = command.args(args).spawn().map_err(ToolboxError::Spawn)?;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(exit_code_of(status));
        }
        if stop.load(atomic::Ordering::Relaxed) {
            child.kill()?;
            child.wait()?;
            return Ok(0);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

pub fn remove(name: &str, force: bool) -> Result<(), ToolboxError> {
    validate_tool_name(name)?;
    let lock = try_tool_lock(name, true)?.ok_or_else(|| ToolboxError::ToolBusy(name.to_owned()))?;
    let installed = read_installed()?;
    let Some(version) = installed.get(name).cloned() else {
        remove_if_present(&tools_root()?.join(name))?;
        remove_if_present(&temp_root()?.join(name))?;
        let _ = lock.delete();
        return Err(ToolboxError::NotInstalled(name.to_owned()));
    };

    if !force {
        let metadata =
            read_package_metadata(name, &version)?.ok_or(ToolboxError::BadPackageMetadata)?;
        if HookKind::PreRemove.select(&metadata.manifest).is_some() {
            check_integrity(name, &version, &metadata)?;
            run_hook(
                &package_root(name, &version)?,
                &metadata.manifest,
                HookKind::PreRemove,
                None,
            )?;
        }
    }

    remove_if_present(&tools_root()?.join(name))?;
    remove_if_present(&data_root()?.join(name))?;
    remove_if_present(&temp_root()?.join(name))?;

    let metadata_lock = try_metadata_lock()?.ok_or(ToolboxError::StoreBusy)?;
    update_installed(&metadata_lock, name, None)?;
    drop(metadata_lock);

    let _ = lock.delete();
    Ok(())
}

fn tool_command(
    root: &Path,
    manifest: &PackageManifest,
    script: Option<&str>,
) -> Result<Command, ToolboxError> {
    let mut command = match manifest.entrypoint.runtime {
        PackageRuntime::Native => {
            Command::new(resolve_package_file(root, &effective_entrypoint(manifest))?)
        }
        PackageRuntime::Python => {
            let python = python_environment_executable(root)?;
            let script =
                resolve_package_file(root, script.unwrap_or(manifest.entrypoint.path.as_str()))?;
            let mut command = Command::new(&python);
            command.arg(script).env("PYTHONDONTWRITEBYTECODE", "1");
            configure_python_command(&mut command, root, &python)?;
            command
        }
    };
    command
        .env("ZWEX_TOOL_NAME", &manifest.name)
        .env("ZWEX_TOOL_VERSION", &manifest.version)
        .env("ZWEX_TOOL_DIR", root)
        .env("ZWEX_DATA_DIR", data_directory(&manifest.name)?);
    Ok(command)
}

fn run_hook(
    root: &Path,
    manifest: &PackageManifest,
    kind: HookKind,
    previous_version: Option<&str>,
) -> Result<(), ToolboxError> {
    let Some(hook) = kind.select(manifest) else {
        return Ok(());
    };
    let mut command = tool_command(root, manifest, hook.script.as_deref())?;
    command
        .args(&hook.args)
        .current_dir(root)
        .env("ZWEX_HOOK", kind.name());
    if let Some(previous) = previous_version {
        command.env("ZWEX_PREVIOUS_VERSION", previous);
    }
    let status = command.status().map_err(ToolboxError::Spawn)?;
    if status.success() {
        Ok(())
    } else {
        Err(ToolboxError::HookFailed {
            hook: kind.name(),
            status: status.code(),
        })
    }
}

fn check_integrity(
    name: &str,
    version: &str,
    metadata: &InstalledPackageMetadata,
) -> Result<(), ToolboxError> {
    let failed = |detail: String| ToolboxError::IntegrityCheckFailed {
        name: name.to_owned(),
        detail,
    };
    let root = package_root(name, version)?;
    verify_installed_files(&root, &metadata.files).map_err(failed)?;
    if metadata.manifest.entrypoint.runtime == PackageRuntime::Python
        && !python_environment_exists(&root)
    {
        return Err(failed("the Python environment is missing".to_owned()));
    }
    if let PackageSource::Official { repository } = &metadata.source
        && let Some(registry) = cached_registry()
        && let Some(entry) = registry.find_by_repository(repository)
        && entry.manifest.version == metadata.manifest.version
        && entry.manifest != metadata.manifest
    {
        return Err(failed(
            "installed manifest differs from the signed registry".to_owned(),
        ));
    }
    Ok(())
}

fn read_package_metadata(
    name: &str,
    version: &str,
) -> Result<Option<InstalledPackageMetadata>, ToolboxError> {
    validate_tool_name(name)?;
    let path = package_root(name, version)?.join(INSTALLED_METADATA_FILENAME);
    match fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(file)
            if file.file_type().is_symlink()
                || !file.is_file()
                || file.len() > MAX_INSTALLED_METADATA_BYTES =>
        {
            return Err(ToolboxError::BadPackageMetadata);
        }
        Ok(_) => {}
    }
    let body = fs::read(&path)?;
    let metadata: InstalledPackageMetadata =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadPackageMetadata)?;
    if metadata.manifest.name != name || metadata.manifest.version != version {
        return Err(ToolboxError::BadPackageMetadata);
    }
    validate_metadata(&metadata)?;
    Ok(Some(metadata))
}

fn validate_metadata(metadata: &InstalledPackageMetadata) -> Result<(), ToolboxError> {
    let bad = || ToolboxError::BadPackageMetadata;
    if metadata.schema != INSTALLED_METADATA_SCHEMA {
        return Err(bad());
    }
    Package::new(metadata.manifest.clone(), metadata.source.clone()).map_err(|_| bad())?;
    if !metadata.manifest.artifacts.contains_key(&metadata.platform)
        || (metadata.platform != "any" && metadata.platform != platform_key())
    {
        return Err(bad());
    }
    if metadata.files.is_empty() || metadata.files.len() > MAX_INSTALLED_FILES {
        return Err(bad());
    }
    let mut previous: Option<&str> = None;
    for file in &metadata.files {
        if validate_relative_package_path(&file.path).is_err()
            || !is_valid_sha256(&file.sha256)
            || file.path == INSTALLED_METADATA_FILENAME
            || previous.is_some_and(|previous| previous >= file.path.as_str())
        {
            return Err(bad());
        }
        previous = Some(&file.path);
    }
    let has = |path: &str| metadata.files.iter().any(|file| file.path == path);
    let hook_script_missing = [HookKind::PostInstall, HookKind::PreRemove]
        .into_iter()
        .filter_map(|kind| kind.select(&metadata.manifest))
        .filter_map(|hook| hook.script.as_deref())
        .any(|script| !has(script));
    if !has(&effective_entrypoint(&metadata.manifest))
        || requirements_of(&metadata.manifest).is_some_and(|requirements| !has(requirements))
        || hook_script_missing
    {
        return Err(bad());
    }
    Ok(())
}

fn verify_installed_files(root: &Path, expected: &[InstalledFileMetadata]) -> Result<(), String> {
    let actual = collect_installed_files(root)?;
    let actual: BTreeMap<&str, &str> = actual
        .iter()
        .map(|file| (file.path.as_str(), file.sha256.as_str()))
        .collect();
    for file in expected {
        match actual.get(file.path.as_str()) {
            None => return Err(format!("{} is missing", file.path)),
            Some(sha256) if !sha256.eq_ignore_ascii_case(&file.sha256) => {
                return Err(format!("{} was modified", file.path));
            }
            Some(_) => {}
        }
    }
    for path in actual.keys() {
        if !expected.iter().any(|file| file.path == *path) {
            return Err(format!("unexpected file {path}"));
        }
    }
    Ok(())
}

fn collect_installed_files(root: &Path) -> Result<Vec<InstalledFileMetadata>, String> {
    let mut files = Vec::new();
    let mut total_bytes = 0_u64;
    collect_recursive(root, root, &mut files, &mut total_bytes)?;
    files.sort_by(|left, right| left.path.cmp(&right.path));
    if files.is_empty() {
        return Err("package contains no regular files".to_owned());
    }
    Ok(files)
}

fn collect_recursive(
    root: &Path,
    directory: &Path,
    files: &mut Vec<InstalledFileMetadata>,
    total_bytes: &mut u64,
) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        entry
            .file_name()
            .into_string()
            .map_err(|_| "installed package contains a non-UTF-8 path".to_owned())?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
        let relative = path
            .strip_prefix(root)
            .map_err(|error| error.to_string())?
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");

        if relative.eq_ignore_ascii_case(".zwex") {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err("the toolbox-managed .zwex path is not a real directory".to_owned());
            }
            continue;
        }
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "installed package contains a symbolic link at {path:?}"
            ));
        }
        if metadata.is_file() && relative == INSTALLED_METADATA_FILENAME {
            continue;
        }
        validate_relative_package_path(&relative).map_err(|error| error.to_string())?;

        if metadata.is_dir() {
            collect_recursive(root, &path, files, total_bytes)?;
        } else if metadata.is_file() {
            if files.len() >= MAX_INSTALLED_FILES {
                return Err(format!(
                    "package contains more than {MAX_INSTALLED_FILES} files"
                ));
            }
            *total_bytes = total_bytes
                .checked_add(metadata.len())
                .filter(|total| *total <= MAX_INSTALLED_BYTES)
                .ok_or_else(|| "installed package exceeds the 1 GiB limit".to_owned())?;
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

fn installed_entries() -> Result<BTreeMap<String, InstalledEntry>, ToolboxError> {
    Ok(read_installed()?
        .into_iter()
        .map(|(name, version)| {
            let metadata = read_package_metadata(&name, &version).ok().flatten();
            (name, InstalledEntry { version, metadata })
        })
        .collect())
}

fn requirements_of(manifest: &PackageManifest) -> Option<&str> {
    manifest
        .dependencies
        .as_ref()
        .and_then(|dependencies| dependencies.requirements.as_deref())
}

fn same_repository(left: &str, right: &str) -> bool {
    left.eq_ignore_ascii_case(right)
}

fn compare_versions(available: &str, installed: &str) -> Result<Ordering, ToolboxError> {
    let parse = |input: &str| {
        Version::parse(input).map_err(|source| ToolboxError::InvalidVersion {
            input: input.chars().take(40).collect(),
            source,
        })
    };
    Ok(parse(available)?.cmp(&parse(installed)?))
}

fn package_root(name: &str, version: &str) -> Result<PathBuf, ToolboxError> {
    Ok(tools_root()?.join(name).join(version))
}

fn data_root() -> Result<PathBuf, ToolboxError> {
    Ok(store_root()?.join(DATA_DIRNAME))
}

fn data_directory(name: &str) -> Result<PathBuf, ToolboxError> {
    let parent = data_root()?;
    prepare_directory(&parent)?;
    let directory = parent.join(name);
    prepare_directory(&directory)?;
    Ok(directory)
}

fn resolve_package_file(root: &Path, relative: &str) -> Result<PathBuf, ToolboxError> {
    validate_relative_package_path(relative)?;
    let mut current = root.to_path_buf();
    let components: Vec<_> = relative.split('/').collect();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                ToolboxError::InvalidManifest(format!(
                    "declared file {relative:?} does not exist in the package"
                ))
            } else {
                ToolboxError::Io(error)
            }
        })?;
        let last = index + 1 == components.len();
        if metadata.file_type().is_symlink()
            || (last && !metadata.is_file())
            || (!last && !metadata.is_dir())
        {
            return Err(ToolboxError::InvalidManifest(format!(
                "declared file {relative:?} is not a regular file inside the package"
            )));
        }
    }
    Ok(current)
}

fn create_parent_directories(root: &Path, relative: &Path) -> Result<(), ToolboxError> {
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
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
                make_directory_private(&current)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn path_exists_no_follow(path: &Path) -> Result<bool, ToolboxError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn unique_path(parent: &Path, prefix: &str) -> PathBuf {
    let counter = UNIQUE_COUNTER.fetch_add(1, atomic::Ordering::Relaxed);
    parent.join(format!(".{prefix}-{}-{counter}.tmp", std::process::id()))
}

fn create_unique_directory(parent: &Path, prefix: &str) -> Result<PathBuf, ToolboxError> {
    for _ in 0..32 {
        let path = unique_path(parent, prefix);
        match fs::create_dir(&path) {
            Ok(()) => {
                make_directory_private(&path)?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique staging directory",
    )
    .into())
}

fn move_aside(path: &Path, temp_directory: &Path) -> Result<Option<PathBuf>, ToolboxError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            Err(ToolboxError::BadPackageMetadata)
        }
        Ok(_) => {
            let backup = unique_path(temp_directory, "package-backup");
            fs::rename(path, &backup)?;
            Ok(Some(backup))
        }
    }
}

fn rollback_activation(destination: &Path, backup: Option<&Path>) -> Result<(), ToolboxError> {
    let _ = fs::remove_dir_all(destination);
    if let Some(backup) = backup {
        fs::rename(backup, destination).map_err(|_| ToolboxError::RollbackFailed {
            backup: backup.to_path_buf(),
        })?;
    }
    Ok(())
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

fn remove_if_present(path: &Path) -> Result<(), ToolboxError> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            Ok(fs::remove_dir_all(path)?)
        }
        Ok(_) => Ok(fs::remove_file(path)?),
    }
}

fn exit_code_of(status: ExitStatus) -> i32 {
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
