use std::process::ExitCode;

use toolbox_core::list;

use super::{REGISTRY_URL, finish};
use crate::ui::Table;

pub fn list_tools() -> ExitCode {
    finish(list(REGISTRY_URL), |tools| {
        let mut table = Table::new(["NAME", "LATEST", "INSTALLED", "DESCRIPTION"]);
        for tool in tools {
            table.push([
                tool.name,
                tool.available_version,
                tool.installed_version.unwrap_or_else(|| "-".to_owned()),
                tool.description,
            ]);
        }
        table.print();
        ExitCode::SUCCESS
    })
}
