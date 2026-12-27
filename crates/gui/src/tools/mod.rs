mod jobs;
mod search;
mod updates;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use toolbox_core::{InstalledTool, Package, ToolInfo, TrustTier};

use self::jobs::Running;
pub use self::jobs::{Action, Confirmation, Job};
use self::search::Search;
pub use self::updates::SelfUpdate;

const REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/timkuessner/zwex-registry/main/registry.json";

enum Message {
    JobFinished {
        key: String,
        error: Option<String>,
    },
    SearchFinished {
        generation: u64,
        result: Result<(Vec<ToolInfo>, Option<String>), String>,
    },
    ToolUpdates(HashMap<String, Arc<Package>>),
    SelfUpdateFound(String),
    SelfUpdateFinished(Result<(), String>),
}

pub struct Entry {
    pub name: String,
    pub repository: String,
    pub verified: bool,
    pub installed: bool,
    pub job: Option<(Job, f32)>,
    pub update: Option<String>,
}

pub struct Tools {
    installed: Vec<InstalledTool>,
    known: Vec<ToolInfo>,
    jobs: HashMap<String, Running>,
    updates: HashMap<String, Arc<Package>>,
    updates_checked_at: Option<f64>,
    self_update: SelfUpdate,
    pub search: Search,
    confirmation: Option<Confirmation>,
    notice: Option<String>,
    loaded: bool,
    was_focused: bool,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
}

impl Default for Tools {
    fn default() -> Self {
        let (sender, receiver) = channel();

        Self {
            installed: Vec::new(),
            known: Vec::new(),
            jobs: HashMap::new(),
            updates: HashMap::new(),
            updates_checked_at: None,
            self_update: SelfUpdate::default(),
            search: Search::default(),
            confirmation: None,
            notice: None,
            loaded: false,
            was_focused: false,
            sender,
            receiver,
        }
    }
}

fn key(repository: &str) -> String {
    repository.to_ascii_lowercase()
}

impl Tools {
    pub fn update(&mut self, ctx: &egui::Context, focused: bool) {
        let first_frame = !self.loaded;
        let refocused = focused && !self.was_focused;
        let mut reload = first_frame || refocused;
        self.was_focused = focused;
        reload |= self.process_messages();

        if reload {
            self.reload_installed();
        }

        if first_frame {
            self.check_self_update(ctx);
        }
        if first_frame || refocused {
            self.check_tool_updates(ctx);
        }

        self.run_due_search(ctx);
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn dismiss_notice(&mut self) {
        self.notice = None;
    }

    pub fn entries(&self) -> Vec<Entry> {
        if !self.search.is_open() {
            return self
                .installed
                .iter()
                .map(|tool| {
                    let verified = tool.source.trust() == TrustTier::Verified;
                    self.entry(&tool.name, tool.source.repository(), verified, true)
                })
                .collect();
        }

        let query = self.search.query.trim().to_lowercase();

        self.known
            .iter()
            .filter(|tool| {
                tool.name.to_lowercase().contains(&query)
                    || tool.description.to_lowercase().contains(&query)
                    || self.search.matched(&tool.repository)
            })
            .map(|tool| {
                let verified = tool.trust == Some(TrustTier::Verified);
                let installed = self.is_installed(tool);
                self.entry(&tool.name, &tool.repository, verified, installed)
            })
            .collect()
    }

    fn entry(&self, name: &str, repository: &str, verified: bool, installed: bool) -> Entry {
        Entry {
            name: name.to_owned(),
            repository: repository.to_owned(),
            verified,
            installed,
            job: self.jobs.get(&key(repository)).map(Running::status),
            update: installed
                .then(|| self.pending_update(name, repository))
                .flatten()
                .map(|package| package.version().to_owned()),
        }
    }

    fn is_installed(&self, tool: &ToolInfo) -> bool {
        self.installed.iter().any(|installed| {
            installed.name == tool.name
                && installed
                    .source
                    .repository()
                    .eq_ignore_ascii_case(&tool.repository)
        })
    }

    fn process_messages(&mut self) -> bool {
        let mut reload = false;

        while let Ok(message) = self.receiver.try_recv() {
            match message {
                Message::JobFinished { key, error } => {
                    self.jobs.remove(&key);
                    if error.is_some() {
                        self.notice = error;
                    }
                    reload = true;
                }
                Message::SearchFinished { generation, result } => {
                    self.finish_search(generation, result);
                }
                Message::ToolUpdates(updates) => self.updates = updates,
                Message::SelfUpdateFound(version) => self.found_self_update(version),
                Message::SelfUpdateFinished(result) => self.finish_self_update(result),
            }
        }

        reload
    }

    fn reload_installed(&mut self) {
        self.loaded = true;

        match toolbox_core::installed_tools() {
            Ok(tools) => {
                for tool in &tools {
                    self.remember(ToolInfo {
                        repository: tool.source.repository().to_owned(),
                        name: tool.name.clone(),
                        trust: Some(tool.source.trust()),
                        latest_version: None,
                        installed_version: Some(tool.version.clone()),
                        description: String::new(),
                    });
                }

                self.installed = tools;
            }
            Err(error) => self.notice = Some(error.to_string()),
        }
    }

    fn remember(&mut self, tool: ToolInfo) {
        let existing = self
            .known
            .iter_mut()
            .find(|old| old.repository.eq_ignore_ascii_case(&tool.repository));

        match existing {
            Some(old) if tool.description.is_empty() => old.trust = tool.trust,
            Some(old) => *old = tool,
            None => self.known.push(tool),
        }
    }
}
