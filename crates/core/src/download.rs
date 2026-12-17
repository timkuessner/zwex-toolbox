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
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf, ToolboxError> {
    let mut response = get(url, None)?;
    let total_size = response.content_length();

    if total_size.is_some_and(|length| length > MAX_DOWNLOAD_BYTES) {
        return Err(ToolboxError::DownloadTooLarge {
            limit: MAX_DOWNLOAD_BYTES,
        });
    }

    let (temporary_path, mut temporary_file) = create_temp_file(directory, filename_prefix)?;
    let result = verify_reader_checksum(
        &mut response,
        &mut temporary_file,
        expected_sha256,
        total_size,
        MAX_DOWNLOAD_BYTES,
        on_progress,
    )
    .and_then(|()| temporary_file.sync_all().map_err(ToolboxError::Io));
    drop(temporary_file);

    match result {
        Ok(()) => Ok(temporary_path),
        Err(error) => {
            let _ = fs::remove_file(&temporary_path);
            Err(error)
        }
    }
}
