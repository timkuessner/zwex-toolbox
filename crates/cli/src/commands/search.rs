use std::process::ExitCode;

use toolbox_core::search_tools;

use super::display::{print_tools, warn_community};
use super::{REGISTRY_URL, finish};

pub fn search(query: &str) -> ExitCode {
    finish(search_tools(REGISTRY_URL, query), |listing| {
        if listing.tools.is_empty() {
            println!("No tools matched {query:?}.");
        } else {
            print_tools(&listing.tools, false);
            println!("\nhint: run `zwex install --search {query}` to choose from these results.");
        }
        if let Some(error) = &listing.community_error {
            warn_community(error);
        }
        ExitCode::SUCCESS
    })
}
