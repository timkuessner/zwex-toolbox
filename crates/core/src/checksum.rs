use std::io::{Read, Write};

use sha2::{Digest, Sha256};

use crate::error::ToolboxError;

pub(crate) const SHA256_HEX_LEN: usize = 64;
const READ_BUF_SIZE: usize = 8 * 1024;

pub(crate) fn is_valid_sha256(value: &str) -> bool {
    value.len() == SHA256_HEX_LEN && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn finalize_hex(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn verify_reader_checksum<R: Read, W: Write>(
    reader: &mut R,
    writer: &mut W,
    expected: &str,
    total: Option<u64>,
    max_bytes: u64,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(), ToolboxError> {
    if !is_valid_sha256(expected) {
        return Err(ToolboxError::InvalidChecksum);
    }
    if total.is_some_and(|total| total > max_bytes) {
        return Err(ToolboxError::DownloadTooLarge { limit: max_bytes });
    }

    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; READ_BUF_SIZE];
    let mut downloaded = 0_u64;

    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(ToolboxError::DownloadInterrupted(error)),
        };

        downloaded = downloaded.saturating_add(count as u64);
        if downloaded > max_bytes {
            return Err(ToolboxError::DownloadTooLarge { limit: max_bytes });
        }

        let chunk = &buffer[..count];
        hasher.update(chunk);
        writer.write_all(chunk)?;
        progress(downloaded, total);
    }

    writer.flush()?;

    let actual = finalize_hex(hasher);
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(ToolboxError::ChecksumMismatch {
            expected: expected.to_ascii_lowercase(),
            actual,
        });
    }

    Ok(())
}

pub(crate) fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; READ_BUF_SIZE];

    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }

    Ok(finalize_hex(hasher))
}
