use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::checksum::is_valid_sha256;
use crate::error::ToolboxError;
use crate::platform::platform_key;
use crate::registry::validate_tool_name;

pub const MANIFEST_SCHEMA: u32 = 1;
pub(crate) const INSTALLED_METADATA_FILENAME: &str = "zwex-installed.json";
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_DESCRIPTION_LEN: usize = 512;
const MAX_LICENSE_LEN: usize = 128;
const MAX_ARTIFACTS: usize = 64;
const MAX_PATH_LEN: usize = 1024;
const MAX_HOOK_ARGS: usize = 64;
const MAX_HOOK_ARG_LEN: usize = 1024;
const MAX_REPOSITORY_COMPONENT_LEN: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageManifest {
    pub schema: u32,
    pub name: String,
    pub version: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub entrypoint: PackageEntrypoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<PackageDependencies>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hooks: Option<PackageHooks>,
    pub artifacts: BTreeMap<String, PackageArtifact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageEntrypoint {
    pub runtime: PackageRuntime,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageDependencies {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requirements: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageHooks {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_install: Option<PackageHook>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_remove: Option<PackageHook>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackageHook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageRuntime {
    Native,
    Python,
}

impl std::fmt::Display for PackageRuntime {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Native => "native",
            Self::Python => "python",
        })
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
        formatter.write_str(match self {
            Self::Binary => "binary",
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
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
            Self::Official { .. } => TrustTier::Verified,
            Self::Unverified { .. } => TrustTier::Unverified,
        }
    }

    pub fn repository(&self) -> &str {
        match self {
            Self::Official { repository } | Self::Unverified { repository } => repository,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustTier {
    Verified,
    Unverified,
}

impl std::fmt::Display for TrustTier {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Verified => "verified",
            Self::Unverified => "unverified",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Package {
    pub manifest: PackageManifest,
    pub source: PackageSource,
}

#[derive(Deserialize)]
struct SchemaProbe {
    schema: u32,
}

fn invalid(message: impl Into<String>) -> ToolboxError {
    ToolboxError::InvalidManifest(message.into())
}

impl PackageManifest {
    pub fn parse(json: &[u8]) -> Result<Self, ToolboxError> {
        if json.len() > MAX_MANIFEST_BYTES {
            return Err(invalid("zwex.json exceeds the 1 MiB size limit"));
        }
        let probe: SchemaProbe =
            serde_json::from_slice(json).map_err(|error| invalid(error.to_string()))?;
        if probe.schema != MANIFEST_SCHEMA {
            return Err(ToolboxError::UnsupportedManifestSchema(probe.schema));
        }
        let manifest: Self =
            serde_json::from_slice(json).map_err(|error| invalid(error.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), ToolboxError> {
        if self.schema != MANIFEST_SCHEMA {
            return Err(ToolboxError::UnsupportedManifestSchema(self.schema));
        }
        validate_tool_name(&self.name).map_err(|error| invalid(error.to_string()))?;
        semver::Version::parse(&self.version)
            .map_err(|error| invalid(format!("invalid semantic version: {error}")))?;

        if self.description.is_empty()
            || self.description.len() > MAX_DESCRIPTION_LEN
            || self.description.chars().any(char::is_control)
        {
            return Err(invalid(
                "description must contain 1 to 512 non-control characters",
            ));
        }
        if self.license.as_ref().is_some_and(|license| {
            license.is_empty()
                || license.len() > MAX_LICENSE_LEN
                || license.chars().any(char::is_control)
        }) {
            return Err(invalid(
                "license must be at most 128 non-control characters",
            ));
        }

        validate_package_file(&self.entrypoint.path, "entrypoint")?;

        if let Some(dependencies) = &self.dependencies {
            if self.entrypoint.runtime != PackageRuntime::Python {
                return Err(invalid(
                    "dependencies are supported only for Python packages",
                ));
            }
            if let Some(requirements) = &dependencies.requirements {
                validate_package_file(requirements, "requirements file")?;
                if requirements.eq_ignore_ascii_case(&self.entrypoint.path) {
                    return Err(invalid("the requirements file and entrypoint must differ"));
                }
            }
        }

        if let Some(hooks) = &self.hooks {
            for (kind, hook) in [
                ("post_install", &hooks.post_install),
                ("pre_remove", &hooks.pre_remove),
            ] {
                if let Some(hook) = hook {
                    validate_hook(kind, hook, self.entrypoint.runtime)?;
                }
            }
        }

        if self.artifacts.is_empty() || self.artifacts.len() > MAX_ARTIFACTS {
            return Err(invalid(format!(
                "artifacts must contain between 1 and {MAX_ARTIFACTS} entries"
            )));
        }
        for (platform, artifact) in &self.artifacts {
            if platform != "any" && !is_valid_platform_key(platform) {
                return Err(invalid(format!(
                    "invalid artifact platform key {platform:?}"
                )));
            }
            validate_artifact(artifact)?;
            if platform == "any"
                && (self.entrypoint.runtime == PackageRuntime::Native
                    || artifact.format == PackageFormat::Binary)
            {
                return Err(invalid(
                    "the 'any' artifact is reserved for Python archives",
                ));
            }
            if artifact.format == PackageFormat::Binary
                && self.entrypoint.runtime != PackageRuntime::Native
            {
                return Err(invalid("binary artifacts require the native runtime"));
            }
        }
        Ok(())
    }
}

impl Package {
    pub fn new(manifest: PackageManifest, source: PackageSource) -> Result<Self, ToolboxError> {
        manifest.validate()?;
        validate_repository(source.repository())?;
        validate_artifact_urls(&manifest, source.repository())?;
        Ok(Self { manifest, source })
    }

    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    pub fn version(&self) -> &str {
        &self.manifest.version
    }

    pub fn description(&self) -> &str {
        &self.manifest.description
    }

    pub fn repository(&self) -> &str {
        self.source.repository()
    }

    pub fn trust(&self) -> TrustTier {
        self.source.trust()
    }

    pub fn artifact_for_current_platform(&self) -> Result<(&str, &PackageArtifact), ToolboxError> {
        let platform = platform_key();
        if let Some((key, artifact)) = self.manifest.artifacts.get_key_value(&platform) {
            return Ok((key.as_str(), artifact));
        }
        if let Some(artifact) = self.manifest.artifacts.get("any") {
            return Ok(("any", artifact));
        }
        Err(ToolboxError::UnsupportedPlatform {
            name: self.manifest.name.clone(),
            platform,
        })
    }
}

pub(crate) fn effective_entrypoint(manifest: &PackageManifest) -> String {
    let path = &manifest.entrypoint.path;
    if cfg!(windows)
        && manifest.entrypoint.runtime == PackageRuntime::Native
        && !path.to_ascii_lowercase().ends_with(".exe")
    {
        format!("{path}.exe")
    } else {
        path.clone()
    }
}

pub fn validate_repository(reference: &str) -> Result<(&str, &str), ToolboxError> {
    let valid = |component: &str| {
        !component.is_empty()
            && component != "."
            && component != ".."
            && component.len() <= MAX_REPOSITORY_COMPONENT_LEN
            && component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    let mut parts = reference.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(owner), Some(repository), None) if valid(owner) && valid(repository) => {
            Ok((owner, repository))
        }
        _ => Err(ToolboxError::InvalidPackageReference(
            reference.chars().take(200).collect(),
        )),
    }
}

fn validate_artifact_urls(
    manifest: &PackageManifest,
    repository: &str,
) -> Result<(), ToolboxError> {
    let prefix = format!(
        "https://github.com/{repository}/releases/download/v{}/",
        manifest.version
    );
    for artifact in manifest.artifacts.values() {
        let matches = artifact
            .url
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(&prefix))
            && artifact.url.get(prefix.len()..) == Some(artifact.file.as_str());
        if !matches {
            return Err(invalid(format!(
                "artifact URL for {:?} must be {prefix}{}",
                artifact.file, artifact.file
            )));
        }
    }
    Ok(())
}

fn validate_hook(
    kind: &str,
    hook: &PackageHook,
    runtime: PackageRuntime,
) -> Result<(), ToolboxError> {
    if let Some(script) = &hook.script {
        if runtime != PackageRuntime::Python {
            return Err(invalid(format!(
                "hooks.{kind}.script is only supported for Python packages; native hooks pass args to the entrypoint"
            )));
        }
        validate_package_file(script, "hook script")?;
    }
    if hook.script.is_none() && hook.args.is_empty() {
        return Err(invalid(format!("hooks.{kind} must set script and/or args")));
    }
    if hook.args.len() > MAX_HOOK_ARGS
        || hook
            .args
            .iter()
            .any(|arg| arg.len() > MAX_HOOK_ARG_LEN || arg.contains('\0'))
    {
        return Err(invalid(format!(
            "hooks.{kind}.args is too long or contains NUL"
        )));
    }
    Ok(())
}

fn validate_package_file(value: &str, description: &str) -> Result<(), ToolboxError> {
    validate_relative_package_path(value)
        .map_err(|_| invalid(format!("unsafe {description} path {value:?}")))?;
    if value.eq_ignore_ascii_case(INSTALLED_METADATA_FILENAME) {
        return Err(invalid(format!(
            "{INSTALLED_METADATA_FILENAME} is reserved for toolbox metadata ({description})"
        )));
    }
    Ok(())
}

pub(crate) fn validate_relative_package_path(value: &str) -> Result<(), ToolboxError> {
    let error = || invalid(format!("unsafe package path {value:?}"));
    if value.is_empty()
        || value.len() > MAX_PATH_LEN
        || value.starts_with('/')
        || value.contains('\\')
        || value.contains(':')
        || value.contains('\0')
    {
        return Err(error());
    }
    let components: Vec<&str> = value.split('/').collect();
    if components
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
        return Err(error());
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
        return Err(invalid("artifact file must be a safe filename"));
    }
    if !is_valid_sha256(&artifact.sha256) {
        return Err(invalid(
            "artifact sha256 must contain exactly 64 hexadecimal characters",
        ));
    }
    let url = reqwest::Url::parse(&artifact.url).map_err(|_| invalid("artifact URL is invalid"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(invalid("artifact URL must be a plain HTTPS URL"));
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
