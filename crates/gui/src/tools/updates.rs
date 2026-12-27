use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use toolbox_core::{Package, ToolUpdateStatus, UpdateStatus, acquire_instance_lock};

use super::{Message, REGISTRY_URL, Tools};

const DOWNLOAD_BASE: &str = "https://github.com/timkuessner/zwex-toolbox/releases/latest/download";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const RECHECK_AFTER: f64 = 600.0;

#[derive(Default)]
pub enum SelfUpdate {
    #[default]
    Hidden,
    Available(String),
    Installing(String),
    Installed(String),
}

impl Tools {
    pub fn self_update(&self) -> &SelfUpdate {
        &self.self_update
    }

    pub fn dismiss_self_update(&mut self) {
        self.self_update = SelfUpdate::Hidden;
    }

    pub fn is_busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    pub(super) fn check_self_update(&self, ctx: &egui::Context) {
        let sender = self.sender.clone();
        let ctx = ctx.clone();

        std::thread::spawn(move || {
            if let Ok(UpdateStatus::Available(version)) =
                toolbox_core::check_for_update(CURRENT_VERSION, DOWNLOAD_BASE)
            {
                let _ = sender.send(Message::SelfUpdateFound(version.to_string()));
                ctx.request_repaint();
            }
        });
    }

    pub(super) fn found_self_update(&mut self, version: String) {
        self.self_update = SelfUpdate::Available(version);
    }

    pub fn install_self_update(&mut self, ctx: &egui::Context) {
        let SelfUpdate::Available(version) = &self.self_update else {
            return;
        };
        if self.is_busy() {
            return;
        }
        self.self_update = SelfUpdate::Installing(version.clone());
        self.notice = None;

        let sender = self.sender.clone();
        let ctx = ctx.clone();

        std::thread::spawn(move || {
            let result = acquire_instance_lock(true).and_then(|_lock| {
                if let UpdateStatus::Available(version) =
                    toolbox_core::check_for_update(CURRENT_VERSION, DOWNLOAD_BASE)?
                {
                    toolbox_core::install_update_from_release(
                        DOWNLOAD_BASE,
                        CURRENT_VERSION,
                        &version,
                    )?;
                }
                Ok(())
            });

            let result = result.map_err(|error| format!("zwex could not update: {error}"));
            let _ = sender.send(Message::SelfUpdateFinished(result));
            ctx.request_repaint();
        });
    }

    pub(super) fn finish_self_update(&mut self, result: Result<(), String>) {
        let SelfUpdate::Installing(version) = std::mem::take(&mut self.self_update) else {
            return;
        };

        match result {
            Ok(()) => self.self_update = SelfUpdate::Installed(version),
            Err(error) => {
                self.self_update = SelfUpdate::Available(version);
                self.notice = Some(error);
            }
        }
    }

    pub(super) fn check_tool_updates(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if self
            .updates_checked_at
            .is_some_and(|checked| now - checked < RECHECK_AFTER)
        {
            return;
        }
        self.updates_checked_at = Some(now);

        let sender = self.sender.clone();
        let ctx = ctx.clone();

        std::thread::spawn(move || {
            let Ok(checks) = toolbox_core::check_updates(REGISTRY_URL, None) else {
                return;
            };

            let updates: HashMap<_, _> = checks
                .into_iter()
                .filter_map(|check| match check.status {
                    ToolUpdateStatus::Available(package) => Some((check.name, Arc::from(package))),
                    _ => None,
                })
                .collect();

            let _ = sender.send(Message::ToolUpdates(updates));
            ctx.request_repaint();
        });
    }

    pub(super) fn pending_update(&self, name: &str, repository: &str) -> Option<&Arc<Package>> {
        let package = self.updates.get(name)?;
        let outdated = self.installed.iter().any(|tool| {
            tool.name == name
                && tool.version != package.version()
                && tool.source.repository().eq_ignore_ascii_case(repository)
                && package.repository().eq_ignore_ascii_case(repository)
        });

        outdated.then_some(package)
    }
}
