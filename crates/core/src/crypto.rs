use std::io::Cursor;

use minisign::{KeyAlgorithm, PublicKeyBox, SignatureBox};
use thiserror::Error;

const REGISTRY_PUBLIC_KEY: &str = include_str!("../keys/registry.pub");

const UPDATE_PUBLIC_KEY: &str = include_str!("../keys/updates.pub");

#[derive(Debug, Error)]
pub(crate) enum CryptoError {
    #[error("invalid Minisign public key: {0}")]
    InvalidPublicKey(String),

    #[error("invalid Minisign signature: {0}")]
    InvalidSignature(String),

    #[error("the public key is not a Minisign 2 SLH-DSA key")]
    WrongKeyAlgorithm,

    #[error("the signature is not a Minisign 2 SLH-DSA signature")]
    WrongSignatureAlgorithm,

    #[error("Minisign 2 verification failed: {0}")]
    VerificationFailed(String),
}

pub(crate) fn verify_registry(data: &[u8], signature: &str) -> Result<(), CryptoError> {
    verify_minisign2(data, signature, REGISTRY_PUBLIC_KEY)
}

pub(crate) fn verify_update(data: &[u8], signature: &str) -> Result<(), CryptoError> {
    verify_minisign2(data, signature, UPDATE_PUBLIC_KEY)
}

fn verify_minisign2(
    data: &[u8],
    signature_text: &str,
    public_key_text: &str,
) -> Result<(), CryptoError> {
    let public_key_box = PublicKeyBox::from_string(public_key_text)
        .map_err(|error| CryptoError::InvalidPublicKey(error.to_string()))?;

    let public_key = public_key_box
        .into_public_key()
        .map_err(|error| CryptoError::InvalidPublicKey(error.to_string()))?;

    if public_key.algorithm() != KeyAlgorithm::SlhDsa {
        return Err(CryptoError::WrongKeyAlgorithm);
    }

    let signature = SignatureBox::from_string(signature_text)
        .map_err(|error| CryptoError::InvalidSignature(error.to_string()))?;

    if signature.algorithm() != KeyAlgorithm::SlhDsa {
        return Err(CryptoError::WrongSignatureAlgorithm);
    }

    minisign::verify(
        &public_key,
        &signature,
        Cursor::new(data),
        true,
        false,
        false,
    )
    .map_err(|error| CryptoError::VerificationFailed(error.to_string()))
}
