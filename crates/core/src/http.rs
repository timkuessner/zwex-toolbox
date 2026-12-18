use std::io::Read;
use std::time::Duration;

use reqwest::blocking::{Client, Response};

use crate::crypto::CryptoError;
use crate::error::ToolboxError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const METADATA_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_METADATA_BYTES: usize = 1024 * 1024;

fn allow_insecure_http() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ZWEX_ALLOW_HTTP").is_some()
}

fn build_client(timeout: Option<Duration>) -> Result<Client, ToolboxError> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .user_agent(concat!("zwex-toolbox/", env!("CARGO_PKG_VERSION")))
        .https_only(!allow_insecure_http())
        .build()
        .map_err(ToolboxError::Network)
}

pub(crate) fn get(url: &str, timeout: Option<Duration>) -> Result<Response, ToolboxError> {
    let response = build_client(timeout)?
        .get(url)
        .send()
        .map_err(ToolboxError::Network)?;

    let status = response.status();
    if !status.is_success() {
        if url.contains("api.github.com")
            && (status == reqwest::StatusCode::FORBIDDEN
                || status == reqwest::StatusCode::TOO_MANY_REQUESTS)
        {
            return Err(ToolboxError::GithubRateLimited);
        }
        eprintln!("HTTP error: {} for {}", status, url);
        return Err(ToolboxError::Http(status));
    }

    Ok(response)
}

pub(crate) fn fetch_bytes(url: &str) -> Result<Vec<u8>, ToolboxError> {
    let mut response = get(url, Some(METADATA_TIMEOUT))?;

    if response
        .content_length()
        .is_some_and(|length| length > MAX_METADATA_BYTES as u64)
    {
        return Err(ToolboxError::ResponseTooLarge {
            limit: MAX_METADATA_BYTES,
        });
    }

    let mut body = Vec::new();

    response
        .by_ref()
        .take((MAX_METADATA_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(ToolboxError::DownloadInterrupted)?;

    if body.len() > MAX_METADATA_BYTES {
        return Err(ToolboxError::ResponseTooLarge {
            limit: MAX_METADATA_BYTES,
        });
    }

    Ok(body)
}

pub(crate) fn fetch_text(url: &str) -> Result<String, ToolboxError> {
    let body = fetch_bytes(url)?;
    String::from_utf8(body).map_err(ToolboxError::InvalidResponseText)
}

pub(crate) fn fetch_signed(
    url: &str,
    verify: fn(&[u8], &str) -> Result<(), CryptoError>,
) -> Result<Vec<u8>, ToolboxError> {
    fetch_signed_document(url, verify).map(|(body, _signature)| body)
}

pub(crate) fn fetch_signed_document(
    url: &str,
    verify: fn(&[u8], &str) -> Result<(), CryptoError>,
) -> Result<(Vec<u8>, String), ToolboxError> {
    let mut retried = false;
    loop {
        let suffix = if retried {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            format!("?nocache={nanos}")
        } else {
            String::new()
        };

        let body = fetch_bytes(&format!("{url}{suffix}"))?;
        let signature = fetch_text(&format!("{url}.minisig2{suffix}"))?;

        match verify(&body, &signature) {
            Ok(()) => return Ok((body, signature)),
            Err(_) if !retried => retried = true,
            Err(error) => return Err(ToolboxError::Signature(error.to_string())),
        }
    }
}
