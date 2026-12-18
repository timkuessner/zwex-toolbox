use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::checksum::is_valid_sha256;
use crate::error::ToolboxError;
use crate::platform::platform_key;
use crate::registry::{ToolEntry, validate_tool_name};

const MANIFEST_SCHEMA: u32 = 1;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_DESCRIPTION_LEN: usize = 512;
const MAX_LICENSE_LEN: usize = 128;
const MAX_ARTIFACTS: usize = 64;
const MAX_PATH_LEN: usize = 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    pub schema: u32,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default)]
    pub license: Option<String>,
    pub entrypoint: PackageEntrypoint,
    #[serde(default)]
    pub dependencies: Option<PackageDependencies>,
    pub artifacts: BTreeMap<String, PackageArtifact>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageEntrypoint {
    pub runtime: PackageRuntime,
    pub path: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageDependencies {
    #[serde(default)]
    pub requirements: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageRuntime {
    Native,
    Python,
    Node,
    Bash,
}

impl std::fmt::Display for PackageRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = match self {
            Self::Native => "native",
            Self::Python => "python",
            Self::Node => "node",
            Self::Bash => "bash",
        };
        formatter.write_str(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageFormat {
    Binary,
    #[serde(rename = "tar.gz")]
    TarGz,
    Zip,
}

impl std::fmt::Display for PackageFormat {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = match self {
            Self::Binary => "binary",
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        };
        formatter.write_str(value)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageArtifact {
    pub file: String,
    pub url: String,
    pub format: PackageFormat,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum PackageSource {
    Official { repository: String },
    Unverified { repository: String },
}

impl PackageSource {
    pub fn trust(&self) -> TrustTier {
        match self {
            Self::Official { .. } => TrustTier::Official,
            Self::Unverified { .. } => TrustTier::Unverified,
        }
    }

    pub fn repository(&self) -> &str {
        match self {
            Self::Official { repository } | Self::Unverified { repository } => repository,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrustTier {
    Official,
    Unverified,
}

impl std::fmt::Display for TrustTier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Official => "official",
            Self::Unverified => "unverified",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Package {
    pub manifest_schema: u32,
    pub name: String,
    pub version: String,
    pub description: String,
    pub license: Option<String>,
    pub entrypoint: PackageEntrypoint,
    pub dependencies: Option<PackageDependencies>,
    pub artifacts: BTreeMap<String, PackageArtifact>,
    pub source: PackageSource,
}

impl PackageManifest {
    pub fn parse(json: &[u8]) -> Result<Self, ToolboxError> {
        if json.len() > MAX_MANIFEST_BYTES {
            return Err(ToolboxError::InvalidManifest(
                "manifest exceeds the 1 MiB size limit".to_owned(),
            ));
        }

        let manifest: Self = serde_json::from_slice(json)
            .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), ToolboxError> {
        if self.schema != MANIFEST_SCHEMA {
            return Err(ToolboxError::UnsupportedManifestSchema(self.schema));
        }

        validate_tool_name(&self.name)
            .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;

        semver::Version::parse(&self.version).map_err(|error| {
            ToolboxError::InvalidManifest(format!("invalid semantic version: {error}"))
        })?;

        if self.description.is_empty()
            || self.description.len() > MAX_DESCRIPTION_LEN
            || self.description.chars().any(char::is_control)
        {
            return Err(ToolboxError::InvalidManifest(
                "description must contain 1 to 512 non-control characters".to_owned(),
            ));
        }

        if self.license.as_ref().is_some_and(|license| {
            license.is_empty()
                || license.len() > MAX_LICENSE_LEN
                || license.chars().any(char::is_control)
        }) {
            return Err(ToolboxError::InvalidManifest(
                "license must be at most 128 non-control characters".to_owned(),
            ));
        }

        validate_relative_package_path(&self.entrypoint.path)?;
        validate_reserved_package_path(&self.entrypoint.path, "entrypoint")?;
        if let Some(dependencies) = &self.dependencies {
            if self.entrypoint.runtime != PackageRuntime::Python {
                return Err(ToolboxError::InvalidManifest(
                    "dependencies.requirements is supported only for Python packages".to_owned(),
                ));
            }
            if let Some(requirements) = &dependencies.requirements {
                validate_relative_package_path(requirements)?;
                validate_reserved_package_path(requirements, "requirements file")?;
                if requirements.eq_ignore_ascii_case(&self.entrypoint.path) {
                    return Err(ToolboxError::InvalidManifest(
                        "the requirements file and entrypoint must be different files".to_owned(),
                    ));
                }
            }
        }

        if self.artifacts.is_empty() || self.artifacts.len() > MAX_ARTIFACTS {
            return Err(ToolboxError::InvalidManifest(format!(
                "artifacts must contain between 1 and {MAX_ARTIFACTS} entries"
            )));
        }

        for (platform, artifact) in &self.artifacts {
            if platform != "any" && !is_valid_platform_key(platform) {
                return Err(ToolboxError::InvalidManifest(format!(
                    "invalid artifact platform key {platform:?}"
                )));
            }

            validate_artifact(artifact)?;

            if platform == "any"
                && (self.entrypoint.runtime == PackageRuntime::Native
                    || artifact.format == PackageFormat::Binary)
            {
                return Err(ToolboxError::InvalidManifest(
                    "the 'any' artifact is reserved for portable script archives".to_owned(),
                ));
            }

            if artifact.format == PackageFormat::Binary
                && self.entrypoint.runtime != PackageRuntime::Native
            {
                return Err(ToolboxError::InvalidManifest(
                    "binary artifacts require the native runtime".to_owned(),
                ));
            }
        }

        Ok(())
    }

    pub fn into_package(self, source: PackageSource) -> Result<Package, ToolboxError> {
        self.validate()?;
        let package = Package {
            manifest_schema: self.schema,
            name: self.name,
            version: self.version,
            description: self.description,
            license: self.license,
            entrypoint: self.entrypoint,
            dependencies: self.dependencies,
            artifacts: self.artifacts,
            source,
        };
        package.validate()?;
        Ok(package)
    }
}

impl Package {
    pub fn from_legacy(entry: &ToolEntry) -> Result<Self, ToolboxError> {
        let entrypoint = if cfg!(windows) {
            format!("{}.exe", entry.name)
        } else {
            entry.name.clone()
        };

        let artifacts = entry
            .assets
            .iter()
            .map(|(platform, asset)| {
                (
                    platform.clone(),
                    PackageArtifact {
                        file: asset.file.clone(),
                        url: format!(
                            "https://github.com/{}/releases/download/v{}/{}",
                            entry.repo, entry.version, asset.file
                        ),
                        format: PackageFormat::Binary,
                        sha256: asset.sha256.clone(),
                    },
                )
            })
            .collect();

        let package = Self {
            manifest_schema: 1,
            name: entry.name.clone(),
            version: entry.version.clone(),
            description: entry.description.clone(),
            license: None,
            entrypoint: PackageEntrypoint {
                runtime: PackageRuntime::Native,
                path: entrypoint,
            },
            dependencies: None,
            artifacts,
            source: PackageSource::Official {
                repository: entry.repo.clone(),
            },
        };
        package.validate()?;
        Ok(package)
    }

    pub fn validate(&self) -> Result<(), ToolboxError> {
        if self.manifest_schema != MANIFEST_SCHEMA {
            return Err(ToolboxError::UnsupportedManifestSchema(
                self.manifest_schema,
            ));
        }
        validate_tool_name(&self.name)
            .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;
        semver::Version::parse(&self.version).map_err(|error| {
            ToolboxError::InvalidManifest(format!("invalid semantic version: {error}"))
        })?;
        if self.description.len() > MAX_DESCRIPTION_LEN
            || self.description.chars().any(char::is_control)
        {
            return Err(ToolboxError::InvalidManifest(
                "description must not exceed 512 non-control characters".to_owned(),
            ));
        }
        if self.license.as_ref().is_some_and(|license| {
            license.is_empty()
                || license.len() > MAX_LICENSE_LEN
                || license.chars().any(char::is_control)
        }) {
            return Err(ToolboxError::InvalidManifest(
                "license must be at most 128 non-control characters".to_owned(),
            ));
        }
        validate_relative_package_path(&self.entrypoint.path)?;
        validate_reserved_package_path(&self.entrypoint.path, "entrypoint")?;
        if let Some(dependencies) = &self.dependencies {
            if self.entrypoint.runtime != PackageRuntime::Python {
                return Err(ToolboxError::InvalidManifest(
                    "dependencies.requirements is supported only for Python packages".to_owned(),
                ));
            }
            if let Some(requirements) = &dependencies.requirements {
                validate_relative_package_path(requirements)?;
                validate_reserved_package_path(requirements, "requirements file")?;
                if requirements.eq_ignore_ascii_case(&self.entrypoint.path) {
                    return Err(ToolboxError::InvalidManifest(
                        "the requirements file and entrypoint must be different files".to_owned(),
                    ));
                }
            }
        }
        if self.artifacts.is_empty() || self.artifacts.len() > MAX_ARTIFACTS {
            return Err(ToolboxError::InvalidManifest(
                "package has an invalid artifact count".to_owned(),
            ));
        }
        for (platform, artifact) in &self.artifacts {
            if platform != "any" && !is_valid_platform_key(platform) {
                return Err(ToolboxError::InvalidManifest(format!(
                    "invalid artifact platform key {platform:?}"
                )));
            }
            validate_artifact(artifact)?;
            if platform == "any"
                && (self.entrypoint.runtime == PackageRuntime::Native
                    || artifact.format == PackageFormat::Binary)
            {
                return Err(ToolboxError::InvalidManifest(
                    "the 'any' artifact is reserved for portable script archives".to_owned(),
                ));
            }
            if artifact.format == PackageFormat::Binary
                && self.entrypoint.runtime != PackageRuntime::Native
            {
                return Err(ToolboxError::InvalidManifest(
                    "binary artifacts require the native runtime".to_owned(),
                ));
            }
        }
        Ok(())
    }

    pub fn artifact_for_current_platform(&self) -> Result<(&str, &PackageArtifact), ToolboxError> {
        let platform = platform_key();
        if let Some((platform_key, artifact)) = self.artifacts.get_key_value(&platform) {
            return Ok((platform_key.as_str(), artifact));
        }
        if let Some(artifact) = self.artifacts.get("any") {
            return Ok(("any", artifact));
        }
        Err(ToolboxError::UnsupportedPlatform {
            name: self.name.clone(),
            platform,
        })
    }
}

pub(crate) fn validate_relative_package_path(value: &str) -> Result<(), ToolboxError> {
    let invalid =
        || ToolboxError::InvalidManifest(format!("unsafe package entrypoint path {value:?}"));

    if value.is_empty()
        || value.len() > MAX_PATH_LEN
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.contains('\\')
        || value.contains(':')
        || value.contains('\0')
    {
        return Err(invalid());
    }

    let components: Vec<&str> = value.split('/').collect();
    if components.is_empty()
        || components
            .first()
            .is_some_and(|component| component.eq_ignore_ascii_case(".zwex"))
        || components.iter().any(|component| {
            component.is_empty()
                || *component == "."
                || *component == ".."
                || component.chars().any(char::is_control)
                || component.ends_with('.')
                || component.ends_with(' ')
                || component
                    .chars()
                    .any(|character| matches!(character, '<' | '>' | '"' | '|' | '?' | '*'))
                || is_windows_reserved_component(component)
        })
    {
        return Err(invalid());
    }

    Ok(())
}

fn validate_reserved_package_path(value: &str, description: &str) -> Result<(), ToolboxError> {
    if value.eq_ignore_ascii_case("zwex-installed.json") {
        return Err(ToolboxError::InvalidManifest(format!(
            "the root-level zwex-installed.json path is reserved for toolbox metadata ({description})"
        )));
    }
    Ok(())
}

fn validate_artifact(artifact: &PackageArtifact) -> Result<(), ToolboxError> {
    if artifact.file.is_empty()
        || artifact.file.len() > 255
        || artifact.file == "."
        || artifact.file == ".."
        || !artifact
            .file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
    {
        return Err(ToolboxError::InvalidManifest(
            "artifact file must be a safe filename".to_owned(),
        ));
    }

    if !is_valid_sha256(&artifact.sha256) {
        return Err(ToolboxError::InvalidManifest(
            "artifact sha256 must contain exactly 64 hexadecimal characters".to_owned(),
        ));
    }

    let url = reqwest::Url::parse(&artifact.url)
        .map_err(|_| ToolboxError::InvalidManifest("artifact URL is invalid".to_owned()))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(ToolboxError::InvalidManifest(
            "artifact URL must be an HTTPS URL without credentials or a fragment".to_owned(),
        ));
    }

    Ok(())
}

fn is_valid_platform_key(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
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
