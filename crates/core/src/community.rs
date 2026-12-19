use serde::Deserialize;

use crate::error::ToolboxError;
use crate::http::fetch_bytes;
use crate::package::{Package, PackageManifest, PackageSource, validate_repository};

const GITHUB_API: &str = "https://api.github.com";
const COMMUNITY_TOPIC: &str = "zwex-tool-unverified";
const RESULTS_PER_PAGE: usize = 20;
const MAX_SEARCH_PAGES: usize = 3;

#[derive(Debug, Deserialize)]
struct Repository {
    full_name: String,
    default_branch: String,
    #[serde(default)]
    topics: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RepositorySearchResponse {
    items: Vec<RepositorySearchItem>,
}

#[derive(Debug, Deserialize)]
struct RepositorySearchItem {
    full_name: String,
    default_branch: String,
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    state: String,
}

pub(crate) fn valid_search_query(query: &str) -> bool {
    let query = query.trim();
    !query.is_empty()
        && query.len() <= 200
        && !query
            .chars()
            .any(|character| character.is_control() || matches!(character, '"' | '\\'))
}

pub(crate) fn search_community(
    query: Option<&str>,
    limit: usize,
) -> Result<Vec<Package>, ToolboxError> {
    let mut search = format!("topic:{COMMUNITY_TOPIC}");
    if let Some(query) = query {
        if !valid_search_query(query) {
            return Err(ToolboxError::InvalidSearchQuery);
        }
        for term in query.split_whitespace() {
            search.push_str(&format!(" \"{term}\""));
        }
    }

    let mut results = Vec::new();
    for page in 1..=MAX_SEARCH_PAGES {
        let mut url = reqwest::Url::parse(&format!("{GITHUB_API}/search/repositories"))
            .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;
        url.query_pairs_mut()
            .append_pair("q", &search)
            .append_pair("per_page", &RESULTS_PER_PAGE.to_string())
            .append_pair("page", &page.to_string())
            .append_pair("sort", "updated");

        let body = fetch_bytes(url.as_str())?;
        let response: RepositorySearchResponse =
            serde_json::from_slice(&body).map_err(|error| {
                ToolboxError::InvalidManifest(format!(
                    "GitHub search response was invalid: {error}"
                ))
            })?;
        let count = response.items.len();

        for item in response.items {
            if results.len() >= limit {
                break;
            }
            let Ok((owner, name)) = validate_repository(&item.full_name) else {
                continue;
            };
            let Ok(manifest) = fetch_manifest(owner, name, &item.default_branch) else {
                continue;
            };
            let source = PackageSource::Unverified {
                repository: format!("{owner}/{name}"),
            };
            if let Ok(package) = Package::new(manifest, source) {
                results.push(package);
            }
        }

        if results.len() >= limit || count < RESULTS_PER_PAGE {
            break;
        }
    }
    Ok(results)
}

pub(crate) fn resolve_community_package(reference: &str) -> Result<Package, ToolboxError> {
    let repository = fetch_repository(reference)?;
    let (owner, name) = validate_repository(&repository.full_name)?;
    let manifest = fetch_manifest(owner, name, &repository.default_branch)?;
    let package = Package::new(
        manifest,
        PackageSource::Unverified {
            repository: format!("{owner}/{name}"),
        },
    )?;
    let (platform, artifact) = package.artifact_for_current_platform()?;

    let tag = format!("v{}", package.version());
    let mut release_url =
        reqwest::Url::parse(&format!("{GITHUB_API}/repos/{owner}/{name}/releases/tags"))
            .map_err(|error| ToolboxError::InvalidPackageReference(error.to_string()))?;
    release_url
        .path_segments_mut()
        .map_err(|_| ToolboxError::InvalidPackageReference(reference.to_owned()))?
        .push(&tag);

    let body = fetch_bytes(release_url.as_str())?;
    let release: Release = serde_json::from_slice(&body)
        .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;
    if release.tag_name != tag {
        return Err(ToolboxError::InvalidManifest(format!(
            "GitHub release tag {:?} does not match version {}",
            release.tag_name,
            package.version()
        )));
    }
    let asset_exists = release.assets.iter().any(|asset| {
        asset.state == "uploaded"
            && asset.name == artifact.file
            && asset.browser_download_url == artifact.url
    });
    if !asset_exists {
        return Err(ToolboxError::InvalidManifest(format!(
            "artifact {:?} for {platform} is not an uploaded asset of release {tag}",
            artifact.file
        )));
    }
    Ok(package)
}

pub(crate) fn fetch_head_manifest(reference: &str) -> Result<Package, ToolboxError> {
    let (owner, name) = validate_repository(reference)?;
    let manifest = fetch_manifest(owner, name, "HEAD")?;
    Package::new(
        manifest,
        PackageSource::Unverified {
            repository: reference.to_owned(),
        },
    )
}

pub(crate) fn fetch_tagged_manifest(
    repository: &str,
    version: &str,
) -> Result<PackageManifest, ToolboxError> {
    let (owner, name) = validate_repository(repository)?;
    fetch_manifest(owner, name, &format!("v{version}"))
}

fn fetch_repository(reference: &str) -> Result<Repository, ToolboxError> {
    let (owner, name) = validate_repository(reference)?;
    let body = fetch_bytes(&format!("{GITHUB_API}/repos/{owner}/{name}"))?;
    let repository: Repository = serde_json::from_slice(&body)
        .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;
    if !repository.full_name.eq_ignore_ascii_case(reference)
        || !valid_ref(&repository.default_branch)
    {
        return Err(ToolboxError::InvalidPackageReference(reference.to_owned()));
    }
    if !repository
        .topics
        .iter()
        .any(|topic| topic == COMMUNITY_TOPIC)
    {
        return Err(ToolboxError::InvalidPackageReference(format!(
            "{reference} does not have the {COMMUNITY_TOPIC} topic"
        )));
    }
    Ok(repository)
}

fn fetch_manifest(
    owner: &str,
    repository: &str,
    git_ref: &str,
) -> Result<PackageManifest, ToolboxError> {
    if !valid_ref(git_ref) {
        return Err(ToolboxError::InvalidPackageReference(format!(
            "invalid git reference {git_ref:?}"
        )));
    }
    let mut url = reqwest::Url::parse("https://raw.githubusercontent.com/")
        .map_err(|error| ToolboxError::InvalidPackageReference(error.to_string()))?;
    {
        let mut segments = url.path_segments_mut().map_err(|_| {
            ToolboxError::InvalidPackageReference("invalid raw GitHub URL".to_owned())
        })?;
        segments.pop_if_empty();
        segments.push(owner);
        segments.push(repository);
        for segment in git_ref.split('/') {
            segments.push(segment);
        }
        segments.push("zwex.json");
    }
    let body = fetch_bytes(url.as_str())?;
    PackageManifest::parse(&body)
}

fn valid_ref(value: &str) -> bool {
    if value.is_empty()
        || value.len() > 200
        || value.starts_with('/')
        || value.ends_with('/')
        || value.contains("..")
        || value.contains('@')
    {
        return false;
    }
    value.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    })
}
