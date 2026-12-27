use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::error::ToolboxError;
use crate::store::{prepare_directory, store_root};

const LOCKS_DIRNAME: &str = "locks";
const TOOL_LOCKS_DIRNAME: &str = "tools";
const INSTANCE_LOCK_FILENAME: &str = "instance.lock";
const METADATA_LOCK_FILENAME: &str = "metadata.lock";
const METADATA_LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(50);
const LOCK_ATTEMPTS: usize = 16;

#[must_use]
pub struct InstanceLock {
    _lock: FileLock,
}

pub(crate) struct FileLock {
    file: File,
    path: PathBuf,
}

impl FileLock {
    pub(crate) fn delete(self) -> std::io::Result<()> {
        let Self { file, path } = self;

        #[cfg(unix)]
        {
            let result = fs::remove_file(path);
            drop(file);
            result
        }

        #[cfg(not(unix))]
        {
            drop(file);
            fs::remove_file(path)
        }
    }
}

#[cfg(unix)]
fn is_current(file: &File, path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;

    let locked = file.metadata()?;
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(found.dev() == locked.dev() && found.ino() == locked.ino()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn is_current(_file: &File, _path: &Path) -> std::io::Result<bool> {
    Ok(true)
}

pub(crate) struct MetadataLock {
    _lock: FileLock,
}

fn locks_directory() -> Result<PathBuf, ToolboxError> {
    let root = store_root()?;
    prepare_directory(&root)?;

    let locks = root.join(LOCKS_DIRNAME);
    prepare_directory(&locks)?;
    Ok(locks)
}

fn open_lock_file(path: &Path) -> Result<File, ToolboxError> {
    let parent = path.parent().ok_or_else(|| {
        ToolboxError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "lock file path has no parent directory",
        ))
    })?;
    prepare_directory(parent)?;

    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x1 | 0x2);
    }

    for _ in 1..LOCK_ATTEMPTS {
        match options.open(path) {
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(32) => {
                thread::sleep(LOCK_RETRY_DELAY);
            }
            result => return Ok(result?),
        }
    }
    Ok(options.open(path)?)
}

fn try_acquire(path: &Path, exclusive: bool) -> Result<Option<FileLock>, ToolboxError> {
    for _ in 0..LOCK_ATTEMPTS {
        let file = open_lock_file(path)?;
        let result = if exclusive {
            file.try_lock()
        } else {
            file.try_lock_shared()
        };

        match result {
            Ok(()) if is_current(&file, path)? => {
                return Ok(Some(FileLock {
                    file,
                    path: path.to_path_buf(),
                }));
            }
            Ok(()) => continue,
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    Ok(None)
}

pub fn acquire_instance_lock(exclusive: bool) -> Result<InstanceLock, ToolboxError> {
    let path = locks_directory()?.join(INSTANCE_LOCK_FILENAME);
    try_acquire(&path, exclusive)?
        .map(|lock| InstanceLock { _lock: lock })
        .ok_or(ToolboxError::InstanceBusy)
}

pub(crate) fn try_tool_lock(name: &str, exclusive: bool) -> Result<Option<FileLock>, ToolboxError> {
    crate::registry::validate_tool_name(name)?;

    let directory = locks_directory()?.join(TOOL_LOCKS_DIRNAME);
    prepare_directory(&directory)?;
    try_acquire(&directory.join(format!("{name}.lock")), exclusive)
}

pub(crate) fn try_metadata_lock() -> Result<Option<MetadataLock>, ToolboxError> {
    let path = locks_directory()?.join(METADATA_LOCK_FILENAME);
    let deadline = Instant::now() + METADATA_LOCK_TIMEOUT;
    loop {
        if let Some(lock) = try_acquire(&path, true)? {
            return Ok(Some(MetadataLock { _lock: lock }));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(LOCK_RETRY_DELAY);
    }
}
