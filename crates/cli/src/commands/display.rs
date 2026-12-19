use toolbox_core::{ToolInfo, ToolboxError, TrustTier};

use crate::errors;
use crate::ui::Table;

pub fn print_tools(tools: &[ToolInfo], numbered: bool) {
    let mut headers = vec![
        "OWNER/REPO",
        "NAME",
        "VERIFIED",
        "VERSION",
        "INSTALLED",
        "DESCRIPTION",
    ];
    if numbered {
        headers.insert(0, "#");
    }
    let mut table = Table::new(headers);
    for (index, tool) in tools.iter().enumerate() {
        let verified = match tool.trust {
            Some(TrustTier::Verified) => "yes",
            Some(TrustTier::Unverified) => "NO",
            None => "?",
        };
        let mut row = vec![
            tool.repository.clone(),
            tool.name.clone(),
            verified.to_owned(),
            tool.latest_version
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
            tool.installed_version
                .clone()
                .unwrap_or_else(|| "-".to_owned()),
            tool.description.clone(),
        ];
        if numbered {
            row.insert(0, (index + 1).to_string());
        }
        table.push(row);
    }
    table.print();
}

pub fn warn_community(error: &ToolboxError) {
    eprintln!("warning: community tools could not be loaded: {error}");
    errors::report_chain(error);
}
