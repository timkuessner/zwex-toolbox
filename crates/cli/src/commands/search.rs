use std::collections::BTreeMap;
use std::process::ExitCode;

use toolbox_core::{
    CommunitySearchResult, ToolStatus, ToolboxError, installed_versions, search_community_packages,
    search_official,
};

use super::{REGISTRY_URL, finish};
use crate::ui::Table;

pub enum Origin {
    Official,
    Community { repository: String },
}

pub struct SearchHit {
    pub name: String,
    pub version: String,
    pub installed: Option<String>,
    pub description: String,
    pub origin: Origin,
}

impl SearchHit {
    pub fn reference(&self) -> &str {
        match &self.origin {
            Origin::Official => &self.name,
            Origin::Community { repository } => repository,
        }
    }

    pub fn is_community(&self) -> bool {
        matches!(self.origin, Origin::Community { .. })
    }

    fn community(result: CommunitySearchResult, installed: &BTreeMap<String, String>) -> Self {
        let CommunitySearchResult { package, .. } = result;
        Self {
            installed: installed.get(&package.name).cloned(),
            origin: Origin::Community {
                repository: package.source.repository().to_string(),
            },
            name: package.name,
            version: package.version,
            description: package.description,
        }
    }

    fn row(&self) -> [String; 5] {
        let (source, description) = match &self.origin {
            Origin::Official => ("official", self.description.clone()),
            Origin::Community { repository } => {
                ("UNVERIFIED", format!("{} ({repository})", self.description))
            }
        };
        [
            self.name.clone(),
            self.version.clone(),
            self.installed.clone().unwrap_or_else(|| "-".to_owned()),
            source.to_owned(),
            description,
        ]
    }
}

impl From<ToolStatus> for SearchHit {
    fn from(tool: ToolStatus) -> Self {
        Self {
            name: tool.name,
            version: tool.available_version,
            installed: tool.installed_version,
            description: tool.description,
            origin: Origin::Official,
        }
    }
}

pub fn find(query: &str, community: bool) -> Result<Vec<SearchHit>, ToolboxError> {
    let mut hits: Vec<SearchHit> = search_official(REGISTRY_URL, query)?
        .into_iter()
        .map(SearchHit::from)
        .collect();
    if community {
        let installed = installed_versions()?;
        hits.extend(
            search_community_packages(query)?
                .into_iter()
                .map(|result| SearchHit::community(result, &installed)),
        );
    }
    Ok(hits)
}

pub fn print_hits(hits: &[SearchHit], numbered: bool) {
    let mut headers = vec!["NAME", "VERSION", "INSTALLED", "SOURCE", "DESCRIPTION"];
    if numbered {
        headers.insert(0, "#");
    }
    let mut table = Table::new(headers);
    for (index, hit) in hits.iter().enumerate() {
        let mut row = hit.row().to_vec();
        if numbered {
            row.insert(0, (index + 1).to_string());
        }
        table.push(row);
    }
    table.print();
}

pub fn search_packages(query: &str, community: bool) -> ExitCode {
    finish(find(query, community), |hits| {
        if hits.is_empty() {
            println!("No packages matched {query:?}.");
            if !community {
                println!("hint: add --community to also search unverified packages.");
            }
        } else {
            print_hits(&hits, false);
            let flag = if community { " --community" } else { "" };
            println!(
                "\nhint: run `zwex install --search {query}{flag}` to pick from these results."
            );
        }
        ExitCode::SUCCESS
    })
}
