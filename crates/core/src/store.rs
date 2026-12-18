use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use semver::Version;

use crate::error::ToolboxError;
use crate::locks::MetadataLock;
use crate::platform::make_directory_private;
use crate::registry::validate_tool_name;

const STORE_DIRNAME: &str = "zwex-toolbox";
const TOOLS_DIRNAME: &str = "tools";
const INSTALLED_FILENAME: &str = "installed.json";
const MAX_INSTALLED_BYTES: u64 = 1024 * 1024;
const TEMP_FILE_ATTEMPTS: usize = 32;
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn store_root() -> Result<PathBuf, ToolboxError> {
    dirs::data_dir()
        .map(|path| path.join(STORE_DIRNAME))
        .ok_or_else(|| {
            ToolboxError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "could not determine the user data directory",
            ))
        })
}

pub(crate) fn tools_root() -> Result<PathBuf, ToolboxError> {
    Ok(store_root()?.join(TOOLS_DIRNAME))
}

pub(crate) fn tool_binary_path(name: &str, version: &str) -> Result<PathBuf, ToolboxError> {
    let filename = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };

    Ok(tools_root()?.join(name).join(version).join(filename))
}

pub(crate) fn prepare_directory(path: &Path) -> Result<(), ToolboxError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(path)?;
        }
        Err(error) => return Err(error.into()),
    }

    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(ToolboxError::BadInstalled);
    }
    make_directory_private(path)?;
    Ok(())
}

fn installed_path() -> Result<PathBuf, ToolboxError> {
    Ok(store_root()?.join(INSTALLED_FILENAME))
}

pub(crate) fn read_installed() -> Result<BTreeMap<String, String>, ToolboxError> {
    let root = store_root()?;
    match fs::symlink_metadata(&root) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(error.into()),
    }

    let path = installed_path()?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BTreeMap::new());
        }
        Err(error) => return Err(error.into()),
    };

    if metadata.len() > MAX_INSTALLED_BYTES {
        return Err(ToolboxError::BadInstalled);
    }

    let body = fs::read(&path)?;
    let installed: BTreeMap<String, String> =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadInstalled)?;

    for (name, version) in &installed {
        if validate_tool_name(name).is_err() || Version::parse(version).is_err() {
            return Err(ToolboxError::BadInstalled);
        }
    }

    Ok(installed)
}

pub(crate) fn update_installed(
    _lock: &MetadataLock,
    name: &str,
    version: Option<&str>,
) -> Result<(), ToolboxError> {
    validate_tool_name(name)?;
    if let Some(version) = version {
        Version::parse(version).map_err(|_| ToolboxError::BadInstalled)?;
    }

    let mut installed = read_installed()?;

    match version {
        Some(version) => {
            installed.insert(name.to_owned(), version.to_owned());
        }
        None => {
            installed.remove(name);
        }
    }

    write_installed(&installed)
}

fn create_temp_file(directory: &Path) -> std::io::Result<(PathBuf, File)> {
    for _ in 0..TEMP_FILE_ATTEMPTS {
        let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(".installed-{}-{counter}.tmp", std::process::id()));

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }

        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique temporary metadata file",
    ))
}

fn write_installed(installed: &BTreeMap<String, String>) -> Result<(), ToolboxError> {
    for (name, version) in installed {
        if validate_tool_name(name).is_err() || Version::parse(version).is_err() {
            return Err(ToolboxError::BadInstalled);
        }
    }

    let root = store_root()?;
    prepare_directory(&root)?;

    let path = root.join(INSTALLED_FILENAME);
    let serialized =
        serde_json::to_vec_pretty(installed).map_err(|_| ToolboxError::BadInstalled)?;
    if serialized.len() as u64 > MAX_INSTALLED_BYTES {
        return Err(ToolboxError::BadInstalled);
    }

    let (temporary_path, mut temporary_file) = create_temp_file(&root)?;
    let write_result = (|| -> std::io::Result<()> {
        temporary_file.write_all(&serialized)?;
        temporary_file.sync_all()
    })();
    drop(temporary_file);

    if let Err(error) = write_result {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }

    if let Err(error) = fs::rename(&temporary_path, &path) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }

    #[cfg(unix)]
    let _ = File::open(&root).and_then(|directory| directory.sync_all());

    Ok(())
}

const CACHE_DIRNAME: &str = "cache";
const REGISTRY_CACHE_FILENAME: &str = "registry.json";
const REGISTRY_SIGNATURE_FILENAME: &str = "registry.json.minisig2";
const TEMP_DIRNAME: &str = "tmp";
const TEMP_RETENTION: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
const CACHE_RETENTION: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

pub(crate) fn cache_root() -> Result<PathBuf, ToolboxError> {
    Ok(store_root()?.join(CACHE_DIRNAME))
}

pub(crate) fn temp_root() -> Result<PathBuf, ToolboxError> {
    Ok(store_root()?.join(TEMP_DIRNAME))
}

pub(crate) fn write_registry_cache(body: &[u8], signature: &str) -> Result<(), ToolboxError> {
    let cache = cache_root()?;
    prepare_directory(&cache)?;
    write_atomic(&cache.join(REGISTRY_CACHE_FILENAME), body)?;
    write_atomic(
        &cache.join(REGISTRY_SIGNATURE_FILENAME),
        signature.as_bytes(),
    )?;
    Ok(())
}

pub(crate) fn read_registry_cache() -> Result<Option<(Vec<u8>, String)>, ToolboxError> {
    let root = store_root()?;
    match fs::symlink_metadata(&root) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let cache = cache_root()?;
    match fs::symlink_metadata(&cache) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Ok(None);
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let body_path = cache.join(REGISTRY_CACHE_FILENAME);
    let signature_path = cache.join(REGISTRY_SIGNATURE_FILENAME);

    let body_metadata = match fs::symlink_metadata(&body_path) {
        Ok(metadata) if !metadata.file_type().is_symlink() && metadata.is_file() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let signature_metadata = match fs::symlink_metadata(&signature_path) {
        Ok(metadata) if !metadata.file_type().is_symlink() && metadata.is_file() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };

    if body_metadata.len() > 1024 * 1024 || signature_metadata.len() > 16 * 1024 {
        return Ok(None);
    }

    let body = fs::read(body_path)?;
    let signature = fs::read_to_string(signature_path)?;
    Ok(Some((body, signature)))
}

pub(crate) fn write_atomic(destination: &Path, contents: &[u8]) -> Result<(), ToolboxError> {
    let parent = destination.parent().ok_or_else(|| {
        ToolboxError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "atomic file path has no parent directory",
        ))
    })?;
    let (temporary_path, mut file) = create_temp_file(parent)?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(contents)?;
        file.sync_all()
    })();
    drop(file);

    if let Err(error) = result {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temporary_path, destination) {
        let _ = fs::remove_file(&temporary_path);
        return Err(error.into());
    }
    Ok(())
}

pub(crate) fn check_store_writable() -> Result<(), ToolboxError> {
    for directory in [store_root()?, temp_root()?, cache_root()?] {
        prepare_directory(&directory)?;
        let (path, mut file) = create_temp_file(&directory)?;
        let write_result = file
            .write_all(b"zwex-doctor-check")
            .and_then(|()| file.sync_all());
        drop(file);
        let remove_result = fs::remove_file(path);
        write_result?;
        remove_result?;
    }
    Ok(())
}

pub(crate) fn clean_store() -> Result<usize, ToolboxError> {
    let root = store_root()?;
    match fs::symlink_metadata(&root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(_) => {}
    }

    let now = std::time::SystemTime::now();
    let mut removed = clean_old_temp_entries(&root, now)?;

    let temporary_directory = root.join(TEMP_DIRNAME);
    match fs::symlink_metadata(&temporary_directory) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(_) => removed += clean_old_temp_entries(&temporary_directory, now)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let cache = cache_root()?;
    match fs::symlink_metadata(&cache) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(ToolboxError::BadInstalled);
        }
        Ok(_) => {
            removed += clean_old_temp_entries(&cache, now)?;
            for filename in [REGISTRY_CACHE_FILENAME, REGISTRY_SIGNATURE_FILENAME] {
                let path = cache.join(filename);
                let is_regular_file = fs::symlink_metadata(&path)
                    .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink());
                if is_regular_file && is_older_than(&path, now, CACHE_RETENTION)? {
                    fs::remove_file(path)?;
                    removed += 1;
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    Ok(removed)
}

fn clean_old_temp_entries(
    directory: &Path,
    now: std::time::SystemTime,
) -> Result<usize, ToolboxError> {
    let mut removed = 0;
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink()
            || !is_zwex_temp_filename(&entry.file_name().to_string_lossy())
            || !is_older_than(&path, now, TEMP_RETENTION)?
        {
            continue;
        }
        if metadata.is_file() {
            fs::remove_file(path)?;
            removed += 1;
        } else if metadata.is_dir() {
            fs::remove_dir_all(path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

fn is_zwex_temp_filename(name: &str) -> bool {
    let Some(name) = name.strip_prefix('.') else {
        return false;
    };
    let parts: Vec<&str> = name.split('-').collect();
    if parts.len() < 3 || parts[..parts.len() - 2].iter().all(|part| part.is_empty()) {
        return false;
    }

    let process_id = parts[parts.len() - 2];
    let counter_and_suffix = parts[parts.len() - 1];
    let Some((counter, suffix)) = counter_and_suffix.split_once('.') else {
        return false;
    };

    process_id.bytes().all(|byte| byte.is_ascii_digit())
        && counter.bytes().all(|byte| byte.is_ascii_digit())
        && (suffix == "tmp" || suffix.starts_with("tmp."))
}

fn is_older_than(
    path: &Path,
    now: std::time::SystemTime,
    retention: std::time::Duration,
) -> Result<bool, ToolboxError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_symlink() || (!metadata.is_file() && !metadata.is_dir()) {
        return Ok(false);
    }
    let modified = metadata.modified()?;
    Ok(now.duration_since(modified).unwrap_or_default() > retention)
}
