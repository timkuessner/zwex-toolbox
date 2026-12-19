use std::collections::BTreeSet;

use serde::Deserialize;

use crate::crypto;
use crate::error::ToolboxError;
use crate::http::fetch_signed_document;
use crate::package::{Package, PackageManifest, PackageSource};
use crate::store::{read_registry_cache, write_registry_cache};

const SCHEMA_VERSION: u32 = 1;
const MAX_PACKAGES: usize = 10_000;

const RESERVED_COMMANDS: [&str; 13] = [
    "help",
    "list",
    "search",
    "install",
    "update",
    "remove",
    "self",
    "self-update",
    "info",
    "sync",
    "verify",
    "clean",
    "doctor",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    pub schema: u32,
    pub packages: Vec<RegistryEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegistryEntry {
    pub repository: String,
    pub manifest: PackageManifest,
}

impl RegistryEntry {
    pub fn to_package(&self) -> Result<Package, ToolboxError> {
        Package::new(
            self.manifest.clone(),
            PackageSource::Official {
                repository: self.repository.clone(),
            },
        )
    }
}

impl Registry {
    pub fn find_by_name(&self, name: &str) -> Option<&RegistryEntry> {
        self.packages
            .iter()
            .find(|entry| entry.manifest.name == name)
    }

    pub fn find_by_repository(&self, repository: &str) -> Option<&RegistryEntry> {
        self.packages
            .iter()
            .find(|entry| entry.repository.eq_ignore_ascii_case(repository))
    }
}

#[derive(Deserialize)]
struct SchemaProbe {
    schema: u32,
}

pub fn fetch_registry(url: &str) -> Result<Registry, ToolboxError> {
    match fetch_signed_document(url, crypto::verify_registry) {
        Ok((body, signature)) => {
            let registry = parse_registry(&body)?;
            let _ = write_registry_cache(&body, &signature);
            Ok(registry)
        }
        Err(error @ ToolboxError::Network(_)) => match read_verified_registry_cache()? {
            Some(registry) => Ok(registry),
            None => Err(error),
        },
        Err(error) => Err(error),
    }
}

pub(crate) fn cached_registry() -> Option<Registry> {
    read_verified_registry_cache().ok().flatten()
}

fn read_verified_registry_cache() -> Result<Option<Registry>, ToolboxError> {
    let Some((body, signature)) = read_registry_cache()? else {
        return Ok(None);
    };
    crypto::verify_registry(&body, &signature)
        .map_err(|error| ToolboxError::Signature(error.to_string()))?;
    parse_registry(&body).map(Some)
}

fn parse_registry(body: &[u8]) -> Result<Registry, ToolboxError> {
    let probe: SchemaProbe = serde_json::from_slice(body).map_err(|_| ToolboxError::BadRegistry)?;
    if probe.schema > SCHEMA_VERSION {
        return Err(ToolboxError::UnsupportedSchema(probe.schema));
    }
    if probe.schema != SCHEMA_VERSION {
        return Err(ToolboxError::BadRegistry);
    }
    let registry: Registry = serde_json::from_slice(body).map_err(|_| ToolboxError::BadRegistry)?;
    validate_registry(&registry)?;
    Ok(registry)
}

fn validate_registry(registry: &Registry) -> Result<(), ToolboxError> {
    if registry.packages.len() > MAX_PACKAGES {
        return Err(ToolboxError::BadRegistry);
    }
    let mut names = BTreeSet::new();
    let mut repositories = BTreeSet::new();
    for entry in &registry.packages {
        entry.to_package().map_err(|_| ToolboxError::BadRegistry)?;
        if !names.insert(entry.manifest.name.as_str())
            || !repositories.insert(entry.repository.to_ascii_lowercase())
        {
            return Err(ToolboxError::BadRegistry);
        }
    }
    Ok(())
}

pub(crate) fn validate_tool_name(name: &str) -> Result<(), ToolboxError> {
    const MAX_NAME_LEN: usize = 64;
    const WINDOWS_RESERVED: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let bytes = name.as_bytes();
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && !WINDOWS_RESERVED.contains(&name)
        && !RESERVED_COMMANDS.contains(&name);
    if valid {
        Ok(())
    } else {
        Err(ToolboxError::InvalidName(
            name.chars().take(MAX_NAME_LEN).collect(),
        ))
    }
}
