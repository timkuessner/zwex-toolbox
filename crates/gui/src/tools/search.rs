use std::time::Duration;

use eframe::egui;
use toolbox_core::ToolInfo;

use super::{Message, REGISTRY_URL, Tools};

const DEBOUNCE: f64 = 0.5;

#[derive(Default)]
pub struct Search {
    pub query: String,
    open: bool,
    loading: bool,
    edited_at: Option<f64>,
    generation: u64,
    matched: Vec<String>,
}

impl Search {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub(super) fn matched(&self, repository: &str) -> bool {
        self.matched.iter().any(|matched| matched == repository)
    }

    fn restart(&mut self) {
        self.loading = true;
        self.matched.clear();
        self.generation += 1;
    }
}

impl Tools {
    pub fn open_search(&mut self, ctx: &egui::Context) {
        self.search.open = true;
        self.fetch(ctx);
    }

    pub fn close_search(&mut self) {
        self.search.restart();
        self.search.loading = false;
        self.search.open = false;
        self.search.edited_at = None;
        self.search.query.clear();
    }

    pub fn query_edited(&mut self, now: f64) {
        self.search.restart();
        self.search.edited_at = Some(now);
    }

    pub(super) fn run_due_search(&mut self, ctx: &egui::Context) {
        let Some(edited_at) = self.search.edited_at else {
            return;
        };

        let wait = edited_at + DEBOUNCE - ctx.input(|input| input.time);
        if wait <= 0.0 {
            self.fetch(ctx);
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }
    }

    pub(super) fn finish_search(
        &mut self,
        generation: u64,
        result: Result<(Vec<ToolInfo>, Option<String>), String>,
    ) {
        if generation != self.search.generation {
            return;
        }

        self.search.loading = false;

        match result {
            Ok((tools, warning)) => {
                for tool in tools {
                    self.search.matched.push(tool.repository.clone());
                    self.remember(tool);
                }
                if warning.is_some() {
                    self.notice = warning;
                }
            }
            Err(error) => self.notice = Some(error),
        }
    }

    fn fetch(&mut self, ctx: &egui::Context) {
        self.search.restart();
        self.search.edited_at = None;
        self.notice = None;

        let generation = self.search.generation;
        let query = self.search.query.trim().to_owned();
        let sender = self.sender.clone();
        let ctx = ctx.clone();

        std::thread::spawn(move || {
            let listing = if query.is_empty() {
                toolbox_core::list_available(REGISTRY_URL)
            } else {
                toolbox_core::search_tools(REGISTRY_URL, &query)
            };

            let result = listing
                .map(|listing| {
                    let warning = listing
                        .community_error
                        .map(|error| format!("Community tools could not be loaded: {error}"));
                    (listing.tools, warning)
                })
                .map_err(|error| error.to_string());

            let _ = sender.send(Message::SearchFinished { generation, result });
            ctx.request_repaint();
        });
    }
}
