use serde::Deserialize;

use crate::error::ToolboxError;
use crate::http::fetch_bytes;
use crate::package::{Package, PackageManifest, PackageSource};

const GITHUB_API: &str = "https://api.github.com";
const COMMUNITY_TOPIC: &str = "zwex-tool-unverified";
const RESULTS_PER_PAGE: usize = 20;
const MAX_SEARCH_PAGES: usize = 3;

#[derive(Debug, Clone)]
pub struct CommunitySearchResult {
    pub package: Package,
    pub repository_url: String,
}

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
    html_url: String,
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

pub fn validate_repository_reference(reference: &str) -> Result<(&str, &str), ToolboxError> {
    let mut parts = reference.split('/');
    let owner = parts.next();
    let repository = parts.next();
    let extra = parts.next();

    let valid_component = |component: &str| {
        !component.is_empty()
            && component != "."
            && component != ".."
            && component.len() <= 100
            && component
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };

    match (owner, repository, extra) {
        (Some(owner), Some(repository), None)
            if valid_component(owner) && valid_component(repository) =>
        {
            Ok((owner, repository))
        }
        _ => Err(ToolboxError::InvalidPackageReference(
            reference.chars().take(200).collect(),
        )),
    }
}

pub fn search_community(query: &str) -> Result<Vec<CommunitySearchResult>, ToolboxError> {
    let query = query.trim();
    if query.is_empty()
        || query.len() > 200
        || query
            .chars()
            .any(|character| character.is_control() || matches!(character, '"' | '\\'))
    {
        return Err(ToolboxError::InvalidPackageReference(
            "community search query must contain 1 to 200 printable characters without quotes or backslashes".to_owned(),
        ));
    }

    let literal_query = query
        .split_whitespace()
        .map(|term| format!("\"{term}\""))
        .collect::<Vec<_>>()
        .join(" ");

    let mut results = Vec::new();
    for page in 1..=MAX_SEARCH_PAGES {
        let mut url = reqwest::Url::parse(&format!("{GITHUB_API}/search/repositories"))
            .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;
        url.query_pairs_mut()
            .append_pair("q", &format!("topic:{COMMUNITY_TOPIC} {literal_query}"))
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

        if response.items.is_empty() {
            break;
        }

        let result_count = response.items.len();
        for repository in response.items {
            let Ok((owner, name)) = validate_repository_reference(&repository.full_name) else {
                continue;
            };
            if !valid_branch(&repository.default_branch) {
                continue;
            }
            let Ok(package) =
                fetch_manifest_for_repository(owner, name, &repository.default_branch)
            else {
                continue;
            };
            results.push(CommunitySearchResult {
                package,
                repository_url: repository.html_url,
            });
        }

        if result_count < RESULTS_PER_PAGE {
            break;
        }
    }

    Ok(results)
}

pub fn community_package_info(reference: &str) -> Result<Package, ToolboxError> {
    let repository = fetch_repository(reference)?;
    if !repository
        .topics
        .iter()
        .any(|topic| topic == COMMUNITY_TOPIC)
    {
        return Err(ToolboxError::InvalidPackageReference(format!(
            "{reference} does not have the {COMMUNITY_TOPIC} topic"
        )));
    }

    let (owner, name) = validate_repository_reference(reference)?;
    fetch_manifest_for_repository(owner, name, &repository.default_branch)
}

pub fn resolve_community_package(reference: &str) -> Result<Package, ToolboxError> {
    let repository = fetch_repository(reference)?;
    if !repository
        .topics
        .iter()
        .any(|topic| topic == COMMUNITY_TOPIC)
    {
        return Err(ToolboxError::InvalidPackageReference(format!(
            "{reference} does not have the {COMMUNITY_TOPIC} topic"
        )));
    }

    let (owner, name) = validate_repository_reference(reference)?;
    let package = fetch_manifest_for_repository(owner, name, &repository.default_branch)?;
    let (platform, artifact) = package.artifact_for_current_platform()?;

    let tag = format!("v{}", package.version);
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
            "GitHub release tag {:?} does not match manifest version {}",
            release.tag_name, package.version
        )));
    }

    let asset_exists = release.assets.iter().any(|release_asset| {
        release_asset.state == "uploaded"
            && release_asset.name == artifact.file
            && release_asset.browser_download_url == artifact.url
    });
    if !asset_exists {
        return Err(ToolboxError::InvalidManifest(format!(
            "manifest artifact {:?} for {platform} does not match an uploaded asset in release {tag}",
            artifact.file
        )));
    }

    Ok(package)
}

fn fetch_repository(reference: &str) -> Result<Repository, ToolboxError> {
    let (owner, name) = validate_repository_reference(reference)?;
    let url = format!("{GITHUB_API}/repos/{owner}/{name}");
    let body = fetch_bytes(&url)?;
    let repository: Repository = serde_json::from_slice(&body)
        .map_err(|error| ToolboxError::InvalidManifest(error.to_string()))?;

    if !repository.full_name.eq_ignore_ascii_case(reference)
        || !valid_branch(&repository.default_branch)
    {
        return Err(ToolboxError::InvalidPackageReference(reference.to_owned()));
    }
    Ok(repository)
}

fn fetch_manifest_for_repository(
    owner: &str,
    repository: &str,
    default_branch: &str,
) -> Result<Package, ToolboxError> {
    if !valid_branch(default_branch) {
        return Err(ToolboxError::InvalidPackageReference(format!(
            "invalid default branch {default_branch:?}"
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
        for segment in default_branch.split('/') {
            segments.push(segment);
        }
        segments.push("zwex.json");
    }

    let body = fetch_bytes(url.as_str())?;
    let manifest = PackageManifest::parse(&body)?;
    manifest.into_package(PackageSource::Unverified {
        repository: format!("{owner}/{repository}"),
    })
}

fn valid_branch(branch: &str) -> bool {
    if branch.is_empty()
        || branch.len() > 200
        || branch.starts_with('/')
        || branch.ends_with('/')
        || branch.contains("..")
        || branch.contains('@')
    {
        return false;
    }
    branch.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    })
}
