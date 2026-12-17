use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use crate::error::ToolboxError;
use crate::store::{prepare_directory, store_root};

const LOCKS_DIRNAME: &str = "locks";
const TOOL_LOCKS_DIRNAME: &str = "tools";
const INSTANCE_LOCK_FILENAME: &str = "instance.lock";
const METADATA_LOCK_FILENAME: &str = "metadata.lock";

#[must_use]
pub struct InstanceLock {
    _lock: FileLock,
}

pub(crate) struct FileLock {
    _file: File,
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

    Ok(options.open(path)?)
}

fn try_acquire(path: &Path, exclusive: bool) -> Result<Option<FileLock>, ToolboxError> {
    let file = open_lock_file(path)?;
    let result = if exclusive {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };

    match result {
        Ok(()) => Ok(Some(FileLock { _file: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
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
    Ok(try_acquire(&path, true)?.map(|lock| MetadataLock { _lock: lock }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn test_lock_path() -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("zwex-lock-test-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        directory.join("test.lock")
    }

    fn remove_test_lock(path: &Path) {
        let _ = std::fs::remove_file(path);
        if let Some(parent) = path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }

    #[test]
    fn shared_locks_coexist_but_exclusive_lock_does_not() {
        let path = test_lock_path();
        let first = try_acquire(&path, false).unwrap().unwrap();
        let second = try_acquire(&path, false).unwrap().unwrap();
        assert!(try_acquire(&path, true).unwrap().is_none());

        drop((first, second));
        assert!(try_acquire(&path, true).unwrap().is_some());
        remove_test_lock(&path);
    }

    #[test]
    fn exclusive_lock_prevents_all_other_locks() {
        let path = test_lock_path();
        let exclusive = try_acquire(&path, true).unwrap().unwrap();

        assert!(try_acquire(&path, true).unwrap().is_none());
        assert!(try_acquire(&path, false).unwrap().is_none());

        drop(exclusive);
        assert!(try_acquire(&path, false).unwrap().is_some());
        remove_test_lock(&path);
    }
}
