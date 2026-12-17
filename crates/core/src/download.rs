use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::checksum::verify_reader_checksum;
use crate::error::ToolboxError;
use crate::http::get;

const TEMP_FILE_ATTEMPTS: usize = 32;
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn safe_filename_parts(prefix: &str) -> (String, String) {
    let path = Path::new(prefix);
    let stem = path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or("download");
    let extension = path.extension().and_then(OsStr::to_str).unwrap_or("");

    let sanitize = |value: &str| -> String {
        value
            .chars()
            .filter(|character| character.is_ascii_alphanumeric() || "._-".contains(*character))
            .take(64)
            .collect()
    };

    let stem = sanitize(stem);
    let extension = sanitize(extension);
    (
        if stem.is_empty() {
            "download".to_owned()
        } else {
            stem
        },
        extension,
    )
}

fn create_temp_file(directory: &Path, prefix: &str) -> std::io::Result<(PathBuf, File)> {
    let (stem, extension) = safe_filename_parts(prefix);

    for _ in 0..TEMP_FILE_ATTEMPTS {
        let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let filename = if extension.is_empty() {
            format!(".{stem}-{}-{counter}.tmp", std::process::id())
        } else {
            format!(".{stem}-{}-{counter}.tmp.{extension}", std::process::id())
        };
        let path = directory.join(filename);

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
        "could not allocate a unique temporary download file",
    ))
}

pub(crate) fn download_verified(
    url: &str,
    directory: &Path,
    filename_prefix: &str,
    expected_sha256: &str,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf, ToolboxError> {
    fs::create_dir_all(directory)?;

    let mut response = get(url, None)?;
    let total = response.content_length();
    let (path, mut file) = create_temp_file(directory, filename_prefix)?;

    let verification = verify_reader_checksum(
        &mut response,
        &mut file,
        expected_sha256,
        total,
        MAX_DOWNLOAD_BYTES,
        progress,
    );

    if let Err(error) = verification {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error);
    }

    if let Err(error) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }

    drop(file);
    Ok(path)
}
