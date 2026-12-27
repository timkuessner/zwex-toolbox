use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use eframe::egui;
use toolbox_core::acquire_instance_lock;

use super::{Entry, Message, REGISTRY_URL, Tools, key};

#[derive(Clone, Copy, PartialEq)]
pub enum Job {
    Run,
    Remove,
    Install,
    Update,
}

#[derive(Clone, Copy)]
pub enum Action {
    Start(Job),
    Stop,
}

#[derive(Clone)]
pub struct Confirmation {
    pub job: Job,
    pub name: String,
    pub repository: String,
}

#[derive(Clone)]
pub(super) struct Running {
    job: Job,
    stop: Arc<AtomicBool>,
    permille: Arc<AtomicU32>,
}

impl Running {
    pub(super) fn status(&self) -> (Job, f32) {
        let progress = self.permille.load(Ordering::Relaxed) as f32 / 1000.0;
        (self.job, progress)
    }
}

impl Tools {
    pub fn perform(&mut self, ctx: &egui::Context, entry: &Entry, action: Action) {
        if matches!(action, Action::Start(Job::Run)) && entry.update.is_some() {
            return;
        }

        match action {
            Action::Stop => {
                if let Some(running) = self.jobs.get(&key(&entry.repository)) {
                    running.stop.store(true, Ordering::Relaxed);
                }
            }
            Action::Start(job) if job == Job::Remove || !entry.verified => {
                self.confirmation = Some(Confirmation {
                    job,
                    name: entry.name.clone(),
                    repository: entry.repository.clone(),
                });
            }
            Action::Start(job) => {
                self.start(ctx, job, entry.name.clone(), entry.repository.clone());
            }
        }
    }

    pub fn confirmation(&self) -> Option<&Confirmation> {
        self.confirmation.as_ref()
    }

    pub fn confirm(&mut self, ctx: &egui::Context, approved: bool) {
        if let Some(pending) = self.confirmation.take()
            && approved
        {
            self.start(ctx, pending.job, pending.name, pending.repository);
        }
    }

    fn start(&mut self, ctx: &egui::Context, job: Job, name: String, repository: String) {
        let key = key(&repository);
        if self.jobs.contains_key(&key) {
            return;
        }

        let running = Running {
            job,
            stop: Arc::new(AtomicBool::new(false)),
            permille: Arc::new(AtomicU32::new(0)),
        };

        let update = match job {
            Job::Update => match self.pending_update(&name, &repository) {
                Some(package) => Some(package.clone()),
                None => return,
            },
            _ => None,
        };

        self.jobs.insert(key.clone(), running.clone());
        self.notice = None;

        let sender = self.sender.clone();
        let ctx = ctx.clone();

        std::thread::spawn(move || {
            let result = acquire_instance_lock(false).and_then(|_lock| match job {
                Job::Run => toolbox_core::run_until(&name, &[], &running.stop),
                Job::Remove => toolbox_core::remove(&name, false).map(|()| 0),
                Job::Install | Job::Update => {
                    let package = match update {
                        Some(package) => package,
                        None => Arc::new(toolbox_core::resolve_package(REGISTRY_URL, &repository)?),
                    };

                    toolbox_core::install_package(&package, |done, total| {
                        if let Some(total) = total.filter(|&total| total > 0) {
                            let progress = done.min(total) * 1000 / total;
                            running.permille.store(progress as u32, Ordering::Relaxed);
                            ctx.request_repaint();
                        }
                    })
                    .map(|_| 0)
                }
            });

            let error = match result {
                Ok(0) => None,
                Ok(code) => Some(format!("{name} exited with code {code}.")),
                Err(error) => Some(format!("{name}: {error}")),
            };

            let _ = sender.send(Message::JobFinished { key, error });
            ctx.request_repaint();
        });
    }
}
