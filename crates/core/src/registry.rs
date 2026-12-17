use std::collections::BTreeMap;
use std::collections::BTreeSet;

use serde::Deserialize;

use crate::checksum::is_valid_sha256;
use crate::crypto;
use crate::error::ToolboxError;
use crate::http::fetch_signed;
use crate::platform::platform_key;

const SCHEMA_VERSION: u32 = 1;
const MAX_TOOLS: usize = 10_000;
const MAX_DESCRIPTION_LEN: usize = 512;
const MAX_ASSET_FILENAME_LEN: usize = 255;

#[derive(Debug, Clone, Deserialize)]
pub struct Registry {
    pub schema: u32,
    pub tools: Vec<ToolEntry>,
}

impl Registry {
    pub fn find(&self, name: &str) -> Option<&ToolEntry> {
        self.tools.iter().find(|tool| tool.name == name)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ToolEntry {
    pub name: String,
    pub description: String,
    pub repo: String,
    pub version: String,
    pub assets: BTreeMap<String, AssetEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssetEntry {
    pub file: String,
    pub sha256: String,
}

#[derive(Deserialize)]
struct SchemaProbe {
    schema: u32,
}

pub fn fetch_registry(url: &str) -> Result<Registry, ToolboxError> {
    let body = fetch_signed(url, crypto::verify_registry)?;

    let probe: SchemaProbe =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadRegistry)?;
    if probe.schema != SCHEMA_VERSION {
        return Err(ToolboxError::UnsupportedSchema(probe.schema));
    }

    let registry: Registry =
        serde_json::from_slice(&body).map_err(|_| ToolboxError::BadRegistry)?;

    validate_registry(&registry)?;

    Ok(registry)
}

fn validate_registry(registry: &Registry) -> Result<(), ToolboxError> {
    if registry.tools.len() > MAX_TOOLS {
        return Err(ToolboxError::BadRegistry);
    }

    let mut names = BTreeSet::new();
    for tool in &registry.tools {
        validate_entry(tool)?;
        if !names.insert(tool.name.as_str()) {
            return Err(ToolboxError::BadRegistry);
        }
    }

    Ok(())
}

pub(crate) fn validate_entry(entry: &ToolEntry) -> Result<(), ToolboxError> {
    validate_tool_name(&entry.name)?;

    let mut repository_parts = entry.repo.split('/');
    let valid_repo = matches!(
        (
            repository_parts.next(),
            repository_parts.next(),
            repository_parts.next()
        ),
        (Some(owner), Some(repository), None)
            if is_safe_component(owner) && is_safe_component(repository)
    );

    let valid_version = semver::Version::parse(&entry.version).is_ok();
    let valid_description = entry.description.len() <= MAX_DESCRIPTION_LEN
        && !entry.description.chars().any(char::is_control);
    let valid_assets = !entry.assets.is_empty()
        && entry.assets.iter().all(|(platform, asset)| {
            is_valid_platform_key(platform)
                && !asset.file.is_empty()
                && asset.file.len() <= MAX_ASSET_FILENAME_LEN
                && is_safe_component(&asset.file)
                && is_valid_sha256(&asset.sha256)
        });

    if valid_repo && valid_version && valid_description && valid_assets {
        Ok(())
    } else {
        Err(ToolboxError::BadRegistry)
    }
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
        && !WINDOWS_RESERVED.contains(&name);

    if valid {
        Ok(())
    } else {
        Err(ToolboxError::InvalidName(
            name.chars().take(MAX_NAME_LEN).collect(),
        ))
    }
}

fn is_safe_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

fn is_valid_platform_key(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
}

pub(crate) fn current_platform_asset(entry: &ToolEntry) -> Result<&AssetEntry, ToolboxError> {
    let platform = platform_key();
    entry
        .assets
        .get(&platform)
        .ok_or_else(|| ToolboxError::UnsupportedPlatform {
            name: entry.name.clone(),
            platform,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_tool_name_accepts_safe_names() {
        for name in ["hello", "hash-dir", "tool123", "a"] {
            assert!(validate_tool_name(name).is_ok());
        }
    }

    #[test]
    fn validate_tool_name_rejects_unsafe_names() {
        for name in [
            "",
            "Hello",
            "has space",
            "../etc",
            "a/b",
            "---",
            "-foo",
            "foo-",
            "con",
            "nul",
            "com1",
        ] {
            assert!(validate_tool_name(name).is_err(), "accepted {name:?}");
        }
    }

    #[test]
    fn registry_parses_and_finds_entries() {
        let json = r#"{
            "schema": 1,
            "tools": [{
                "name": "hello",
                "description": "Says hello",
                "repo": "tim/hello",
                "version": "0.1.0",
                "assets": {
                    "linux-x86_64": {
                        "file": "hello-linux-x86_64",
                        "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    }
                }
            }]
        }"#;

        let registry: Registry = serde_json::from_str(json).unwrap();
        assert!(registry.find("hello").is_some());
        assert!(registry.find("nope").is_none());
        assert_eq!(registry.tools[0].assets.len(), 1);
        assert!(validate_registry(&registry).is_ok());
    }

    #[test]
    fn registry_rejects_unsafe_assets_and_duplicate_names() {
        let make_entry = |file: &str| ToolEntry {
            name: "hello".to_owned(),
            description: "Says hello".to_owned(),
            repo: "tim/hello".to_owned(),
            version: "0.1.0".to_owned(),
            assets: BTreeMap::from([(
                "linux-x86_64".to_owned(),
                AssetEntry {
                    file: file.to_owned(),
                    sha256: "a".repeat(64),
                },
            )]),
        };

        assert!(validate_entry(&make_entry("../hello")).is_err());
        let registry = Registry {
            schema: SCHEMA_VERSION,
            tools: vec![make_entry("hello"), make_entry("hello")],
        };
        assert!(matches!(
            validate_registry(&registry),
            Err(ToolboxError::BadRegistry)
        ));
    }

    #[test]
    fn current_platform_key_is_valid() {
        let key = platform_key();
        assert!(!key.is_empty());
        assert!(is_valid_platform_key(&key));
    }
}
