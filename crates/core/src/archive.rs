use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;

use crate::error::ToolboxError;
use crate::package::PackageFormat;
use crate::platform::make_directory_private;

const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_TOTAL_UNCOMPRESSED_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ARCHIVE_PATH_BYTES: usize = 1024;

pub(crate) fn extract_archive(
    archive_path: &Path,
    format: PackageFormat,
    destination: &Path,
) -> Result<(), ToolboxError> {
    match fs::symlink_metadata(destination) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        _ => {
            return Err(ToolboxError::Archive(
                "extraction destination must be a newly created real directory".to_owned(),
            ));
        }
    }

    match format {
        PackageFormat::TarGz => extract_tar_gz(archive_path, destination),
        PackageFormat::Zip => extract_zip(archive_path, destination),
        PackageFormat::Binary => Err(ToolboxError::Archive(
            "binary artifacts are not archives".to_owned(),
        )),
    }
}

fn extract_tar_gz(archive_path: &Path, destination: &Path) -> Result<(), ToolboxError> {
    let input = File::open(archive_path)?;
    let decoder = GzDecoder::new(input);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| ToolboxError::Archive(error.to_string()))?;

    let mut seen = BTreeMap::<String, bool>::new();
    let mut canonical_paths = BTreeMap::<String, String>::new();
    let mut declared_directories = BTreeSet::<String>::new();
    let mut total_bytes = 0_u64;
    let mut count = 0_usize;

    for entry in entries {
        let mut entry = entry.map_err(|error| ToolboxError::Archive(error.to_string()))?;
        count += 1;
        if count > MAX_ARCHIVE_ENTRIES {
            return Err(ToolboxError::Archive(format!(
                "archive contains more than {MAX_ARCHIVE_ENTRIES} entries"
            )));
        }

        let raw_path = entry
            .path()
            .map_err(|error| ToolboxError::Archive(error.to_string()))?;
        let raw_path = raw_path
            .to_str()
            .ok_or_else(|| ToolboxError::Archive("archive paths must be valid UTF-8".to_owned()))?
            .to_owned();
        let relative = safe_archive_path(&raw_path)?;
        let key = path_key(&relative);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            register_directory(
                destination,
                &relative,
                &key,
                &mut seen,
                &mut canonical_paths,
                &mut declared_directories,
            )?;
            continue;
        }

        if raw_path.ends_with('/') || !entry_type.is_file() {
            return Err(ToolboxError::Archive(format!(
                "unsupported tar entry type at {raw_path:?}; links and special files are rejected"
            )));
        }

        let declared_size = entry
            .header()
            .size()
            .map_err(|error| ToolboxError::Archive(error.to_string()))?;
        if declared_size > MAX_FILE_BYTES {
            return Err(ToolboxError::Archive(format!(
                "file {raw_path:?} exceeds the per-file extraction limit"
            )));
        }
        if declared_size > MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(total_bytes) {
            return Err(ToolboxError::Archive(
                "archive exceeds the total uncompressed-size limit".to_owned(),
            ));
        }

        let mut output = create_archive_file(
            destination,
            &relative,
            &key,
            &mut seen,
            &mut canonical_paths,
        )?;
        let remaining_total = MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(total_bytes);
        let copied = copy_bounded(&mut entry, &mut output, declared_size, remaining_total)?;
        if copied != declared_size {
            return Err(ToolboxError::Archive(format!(
                "file {raw_path:?} has an unexpected uncompressed size"
            )));
        }
        total_bytes = checked_total(total_bytes, copied)?;
    }

    Ok(())
}

fn extract_zip(archive_path: &Path, destination: &Path) -> Result<(), ToolboxError> {
    let input = File::open(archive_path)?;
    let mut archive =
        zip::ZipArchive::new(input).map_err(|error| ToolboxError::Archive(error.to_string()))?;

    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(ToolboxError::Archive(format!(
            "archive contains more than {MAX_ARCHIVE_ENTRIES} entries"
        )));
    }
    if archive.has_duplicate_names() {
        return Err(ToolboxError::Archive(
            "archive contains duplicate paths".to_owned(),
        ));
    }
    archive
        .validate_header_consistency()
        .map_err(|error| ToolboxError::Archive(error.to_string()))?;

    let mut seen = BTreeMap::<String, bool>::new();
    let mut canonical_paths = BTreeMap::<String, String>::new();
    let mut declared_directories = BTreeSet::<String>::new();
    let mut total_bytes = 0_u64;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| ToolboxError::Archive(error.to_string()))?;
        let raw_path = entry
            .name()
            .map_err(|error| ToolboxError::Archive(error.to_string()))?
            .into_owned();
        let relative = safe_archive_path(&raw_path)?;
        let key = path_key(&relative);

        if entry.is_symlink() || (!entry.is_dir() && !entry.is_file()) {
            return Err(ToolboxError::Archive(format!(
                "unsupported zip entry type at {raw_path:?}; links and special files are rejected"
            )));
        }

        if entry.is_dir() {
            register_directory(
                destination,
                &relative,
                &key,
                &mut seen,
                &mut canonical_paths,
                &mut declared_directories,
            )?;
            continue;
        }

        if raw_path.ends_with('/') {
            return Err(ToolboxError::Archive(format!(
                "file entry {raw_path:?} has a directory-style path"
            )));
        }

        let declared_size = entry.size();
        if declared_size > MAX_FILE_BYTES {
            return Err(ToolboxError::Archive(format!(
                "file {raw_path:?} exceeds the per-file extraction limit"
            )));
        }
        if declared_size > MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(total_bytes) {
            return Err(ToolboxError::Archive(
                "archive exceeds the total uncompressed-size limit".to_owned(),
            ));
        }

        let mut output = create_archive_file(
            destination,
            &relative,
            &key,
            &mut seen,
            &mut canonical_paths,
        )?;
        let remaining_total = MAX_TOTAL_UNCOMPRESSED_BYTES.saturating_sub(total_bytes);
        let copied = copy_bounded(&mut entry, &mut output, declared_size, remaining_total)?;
        if copied != declared_size {
            return Err(ToolboxError::Archive(format!(
                "file {raw_path:?} has an unexpected uncompressed size"
            )));
        }
        total_bytes = checked_total(total_bytes, copied)?;
    }

    Ok(())
}

fn safe_archive_path(raw: &str) -> Result<PathBuf, ToolboxError> {
    let invalid = || ToolboxError::Archive(format!("unsafe archive path {raw:?}"));

    if raw.is_empty()
        || raw.len() > MAX_ARCHIVE_PATH_BYTES
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.contains('\0')
    {
        return Err(invalid());
    }

    let trimmed = raw.strip_suffix('/').unwrap_or(raw);
    if trimmed.is_empty() {
        return Err(invalid());
    }
    if !trimmed.contains('/') && trimmed.eq_ignore_ascii_case("zwex-installed.json") {
        return Err(ToolboxError::Archive(
            "the root-level zwex-installed.json path is reserved for toolbox metadata".to_owned(),
        ));
    }
    if trimmed
        .split('/')
        .next()
        .is_some_and(|component| component.eq_ignore_ascii_case(".zwex"))
    {
        return Err(ToolboxError::Archive(
            "the root-level .zwex directory is reserved for toolbox-managed files".to_owned(),
        ));
    }

    let mut relative = PathBuf::new();
    for component in trimmed.split('/') {
        if component.is_empty()
            || component == "."
            || component == ".."
            || component.chars().any(char::is_control)
            || component.ends_with('.')
            || component.ends_with(' ')
            || component
                .chars()
                .any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
            || is_windows_reserved_component(component)
        {
            return Err(invalid());
        }
        relative.push(component);
    }
    Ok(relative)
}

fn path_key(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .collect::<Vec<_>>()
        .join("/")
}

fn is_windows_reserved_component(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "conin$"
            | "conout$"
            | "com¹"
            | "com²"
            | "com³"
            | "lpt¹"
            | "lpt²"
            | "lpt³"
    ) || (stem.len() == 4
        && (stem.starts_with("com") || stem.starts_with("lpt"))
        && stem.as_bytes()[3].is_ascii_digit()
        && stem.as_bytes()[3] != b'0')
}

fn register_directory(
    root: &Path,
    relative: &Path,
    key: &str,
    seen: &mut BTreeMap<String, bool>,
    canonical_paths: &mut BTreeMap<String, String>,
    declared_directories: &mut BTreeSet<String>,
) -> Result<(), ToolboxError> {
    if seen.get(key).is_some_and(|is_file| *is_file) {
        return Err(ToolboxError::Archive(format!(
            "archive path {key:?} conflicts with an existing file"
        )));
    }
    register_canonical_path(relative, key, canonical_paths)?;
    if !declared_directories.insert(key.to_owned()) {
        return Err(ToolboxError::Archive(format!(
            "archive contains duplicate directory path {key:?}"
        )));
    }
    ensure_parent_directories(root, relative, seen, canonical_paths)?;
    let target = root.join(relative);
    ensure_real_directory(&target)?;
    seen.insert(key.to_owned(), false);
    Ok(())
}

fn create_archive_file(
    root: &Path,
    relative: &Path,
    key: &str,
    seen: &mut BTreeMap<String, bool>,
    canonical_paths: &mut BTreeMap<String, String>,
) -> Result<File, ToolboxError> {
    if seen.contains_key(key) {
        return Err(ToolboxError::Archive(format!(
            "archive contains duplicate or conflicting path {key:?}"
        )));
    }
    register_canonical_path(relative, key, canonical_paths)?;
    ensure_parent_directories(root, relative, seen, canonical_paths)?;

    let target = root.join(relative);
    if fs::symlink_metadata(&target).is_ok() {
        return Err(ToolboxError::Archive(format!(
            "archive path {key:?} already exists"
        )));
    }

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&target)?;
    seen.insert(key.to_owned(), true);
    Ok(file)
}

fn ensure_parent_directories(
    root: &Path,
    relative: &Path,
    seen: &mut BTreeMap<String, bool>,
    canonical_paths: &mut BTreeMap<String, String>,
) -> Result<(), ToolboxError> {
    let Some(parent) = relative.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }

    let mut current = PathBuf::new();
    for component in parent.components() {
        current.push(component.as_os_str());
        let key = path_key(&current);
        register_canonical_path(&current, &key, canonical_paths)?;
        if seen.get(&key).is_some_and(|is_file| *is_file) {
            return Err(ToolboxError::Archive(format!(
                "archive path {key:?} is a file but is also used as a directory"
            )));
        }
        let target = root.join(&current);
        ensure_real_directory(&target)?;
        seen.insert(key, false);
    }
    Ok(())
}

fn register_canonical_path(
    relative: &Path,
    key: &str,
    canonical_paths: &mut BTreeMap<String, String>,
) -> Result<(), ToolboxError> {
    let display = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    if let Some(previous) = canonical_paths.get(key) {
        if previous != &display {
            return Err(ToolboxError::Archive(format!(
                "archive contains case-colliding paths {previous:?} and {display:?}"
            )));
        }
    } else {
        canonical_paths.insert(key.to_owned(), display);
    }
    Ok(())
}

fn ensure_real_directory(path: &Path) -> Result<(), ToolboxError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            Err(ToolboxError::Archive(format!(
                "archive path component {path:?} is not a real directory"
            )))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path)?;
            make_directory_private(path)?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

fn copy_bounded(
    reader: &mut impl Read,
    writer: &mut impl Write,
    declared_size: u64,
    remaining_total: u64,
) -> Result<u64, ToolboxError> {
    let mut copied = 0_u64;
    let mut buffer = [0_u8; 16 * 1024];

    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        copied = copied.saturating_add(count as u64);
        if copied > MAX_FILE_BYTES || copied > declared_size || copied > remaining_total {
            return Err(ToolboxError::Archive(
                "archive entry exceeded its declared or permitted size".to_owned(),
            ));
        }
        writer.write_all(&buffer[..count])?;
    }

    writer.flush()?;
    Ok(copied)
}

fn checked_total(total: u64, added: u64) -> Result<u64, ToolboxError> {
    let next = total
        .checked_add(added)
        .ok_or_else(|| ToolboxError::Archive("archive size overflow".to_owned()))?;
    if next > MAX_TOTAL_UNCOMPRESSED_BYTES {
        return Err(ToolboxError::Archive(format!(
            "archive exceeds the {MAX_TOTAL_UNCOMPRESSED_BYTES}-byte uncompressed-size limit"
        )));
    }
    Ok(next)
}
