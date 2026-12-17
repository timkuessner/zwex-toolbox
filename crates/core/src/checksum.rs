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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn checksum_verification_copies_content_on_success() {
        let payload = b"hello world";
        let mut hasher = Sha256::new();
        hasher.update(payload);
        let expected = finalize_hex(hasher);

        let mut reader = Cursor::new(payload);
        let mut output = Vec::new();
        verify_reader_checksum(
            &mut reader,
            &mut output,
            &expected,
            Some(11),
            1024,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(output, payload);
    }

    #[test]
    fn checksum_verification_rejects_tampered_content() {
        let expected = "0".repeat(SHA256_HEX_LEN);
        let mut reader = Cursor::new(b"tampered data");
        let mut output = Vec::new();

        let error =
            verify_reader_checksum(&mut reader, &mut output, &expected, None, 1024, |_, _| {})
                .unwrap_err();
        assert!(matches!(error, ToolboxError::ChecksumMismatch { .. }));
    }

    #[test]
    fn checksum_verification_enforces_size_limit() {
        let expected = "0".repeat(SHA256_HEX_LEN);
        let mut reader = Cursor::new(vec![0_u8; 100]);
        let mut output = Vec::new();

        let error =
            verify_reader_checksum(&mut reader, &mut output, &expected, None, 10, |_, _| {})
                .unwrap_err();
        assert!(matches!(
            error,
            ToolboxError::DownloadTooLarge { limit: 10 }
        ));
    }
}
