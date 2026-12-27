use eframe::egui::{self, Color32, Rect, pos2, vec2};

use crate::tools::{Action, Entry, Job};
use crate::{assets, theme};

use super::widgets::{paint_icon, paint_progress};

const HEIGHT: f32 = 52.0;
const BUTTON_HEIGHT: f32 = HEIGHT - 2.0 * theme::CARD_PADDING as f32;
const MAIN_WIDTH: f32 = 48.0;
const HOLD_SECONDS: f32 = 0.8;
const RELEASE_SECONDS: f32 = 0.25;

pub fn show(ui: &mut egui::Ui, entry: &Entry) -> Option<Action> {
    let size = vec2(ui.available_width(), HEIGHT);
    let (rect, row) = ui.allocate_exact_size(size, egui::Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    if hovered || row.has_focus() {
        ui.painter()
            .rect_filled(rect, theme::RADIUS_MEDIUM, Color32::from_white_alpha(18));
    }

    let id = ui.scope_id().with(&entry.repository);
    let slot = |center_x: f32, width: f32| {
        Rect::from_center_size(pos2(center_x, rect.center().y), vec2(width, BUTTON_HEIGHT))
    };

    let main = slot(
        rect.right() - f32::from(theme::CARD_PADDING) - MAIN_WIDTH / 2.0,
        MAIN_WIDTH,
    );
    let job = entry.job.map(|(job, _)| job);
    let progress = entry.job.map(|(_, progress)| progress);
    let mut action = None;

    let text_right = if entry.installed && job != Some(Job::Install) {
        if delete_button(ui, main, id.with("delete"), job.is_none()) {
            action = Some(Action::Start(Job::Remove));
        }

        let side = slot(main.left() - 4.0 - BUTTON_HEIGHT / 2.0, BUTTON_HEIGHT);
        let running = job == Some(Job::Run);

        if entry.update.is_some() && !running && job != Some(Job::Remove) {
            if update_button(ui, side, id.with("update"), progress) {
                action = Some(Action::Start(Job::Update));
            }
        } else {
            let row = (running || entry.update.is_none()).then_some(&row);
            let highlight = hovered && (running || !ui.rect_contains_pointer(main));
            if let Some(chosen) = play_button(ui, side, id.with("play"), job, row, highlight) {
                action = Some(chosen);
            }
        }
        side.left() - 4.0
    } else {
        if install_button(ui, main, id.with("install"), progress) {
            action = Some(Action::Start(Job::Install));
        }
        main.left() - 4.0
    };

    labels(ui, entry, rect, text_right);
    action
}

fn play_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: egui::Id,
    job: Option<Job>,
    row: Option<&egui::Response>,
    highlight: bool,
) -> Option<Action> {
    let running = job == Some(Job::Run);
    let enabled = running || job.is_none();
    let mut response = ui.interact(rect, id, egui::Sense::click());
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let lit = enabled && (response.hovered() || response.has_focus());
    if lit {
        ui.painter()
            .rect_filled(rect, theme::RADIUS_SMALL, theme::dim(theme::GREEN));
    }

    let color = if lit {
        theme::TEXT
    } else if enabled && highlight {
        theme::GREEN
    } else {
        theme::TEXT_MUTED
    };
    let icon = if running { assets::PAUSE } else { assets::PLAY };
    paint_icon(ui, icon, rect.center(), 16.0, color);

    let clicked = response.clicked() || row.is_some_and(egui::Response::clicked);
    if !clicked || !enabled {
        None
    } else if running {
        Some(Action::Stop)
    } else {
        Some(Action::Start(Job::Run))
    }
}

fn update_button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, progress: Option<f32>) -> bool {
    let response = button(ui, rect, id, "Update");

    if let Some(progress) = progress {
        paint_progress(ui, rect, progress, theme::YELLOW);
        centered_text(ui, rect, &percent(progress), 9.0, theme::TEXT);
        return false;
    }

    let lit = response.hovered() || response.has_focus();
    if lit {
        ui.painter()
            .rect_filled(rect, theme::RADIUS_SMALL, theme::dim(theme::YELLOW));
    }
    let color = if lit { theme::TEXT } else { theme::YELLOW };
    paint_icon(ui, assets::UPDATE, rect.center(), 16.0, color);
    response.clicked()
}

fn install_button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, progress: Option<f32>) -> bool {
    let response = button(ui, rect, id, "Install");
    let idle = progress.is_none();
    let lit = idle && (response.hovered() || response.has_focus());

    let fill = if lit {
        theme::BLUE
    } else {
        theme::dim(theme::BLUE)
    };
    ui.painter().rect_filled(rect, theme::RADIUS_SMALL, fill);
    paint_progress(ui, rect, progress.unwrap_or(0.0), theme::BLUE);

    let text = progress.map_or_else(|| "Install".to_owned(), percent);
    centered_text(ui, rect, &text, 13.0, theme::TEXT);

    idle && response.clicked()
}

fn delete_button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, enabled: bool) -> bool {
    let sense = if enabled {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let mut response = ui.interact(rect, id, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Delete"));
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let key_held = response.has_focus()
        && ui.input(|i| i.key_down(egui::Key::Enter) || i.key_down(egui::Key::Space));
    let pointer_held = response.is_pointer_button_down_on() && response.contains_pointer();
    let held = enabled && (key_held || pointer_held);

    let before: f32 = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
    let dt = ui.input(|input| input.stable_dt).min(0.05);
    let step = if held {
        dt / HOLD_SECONDS
    } else {
        -dt / RELEASE_SECONDS
    };
    let progress = (before + step).clamp(0.0, 1.0);
    ui.data_mut(|data| data.insert_temp(id, progress));
    if held || progress > 0.0 {
        ui.ctx().request_repaint();
    }

    let lit = enabled && (response.hovered() || response.has_focus() || progress > 0.0);
    if lit {
        ui.painter()
            .rect_filled(rect, theme::RADIUS_SMALL, theme::dim(theme::RED));
    }
    paint_progress(ui, rect, progress, theme::RED);

    let color = if !enabled {
        theme::dim(theme::TEXT_MUTED)
    } else if lit {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    centered_text(ui, rect, "Del", 13.0, color);

    before < 1.0 && progress >= 1.0
}

fn button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, label: &str) -> egui::Response {
    let response = ui
        .interact(rect, id, egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

fn centered_text(ui: &egui::Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        theme::light(size),
        color,
    );
}

fn percent(progress: f32) -> String {
    format!("{:.0}%", progress * 100.0)
}

fn labels(ui: &egui::Ui, entry: &Entry, rect: Rect, right: f32) {
    let left = rect.left() + 12.0;
    let width = right - left;
    let line = |text: &str, font, color, width| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };

    let name = line(&entry.name, theme::bold(14.0), theme::TEXT, width - 18.0);
    let name_width = name.size().x;
    ui.painter()
        .galley(pos2(left, rect.top() + 9.0), name, theme::TEXT);

    if entry.verified {
        let center = pos2(left + name_width + 11.0, rect.top() + 18.0);
        paint_icon(ui, assets::CHECK, center, 13.0, theme::GREEN);
    }

    let available = entry
        .update
        .as_ref()
        .map(|version| format!("Version {version} is available"));
    let subtitle = match entry.job {
        Some((Job::Run, _)) => "Running…",
        Some((Job::Remove, _)) => "Deleting…",
        Some((Job::Install, _)) => "Installing…",
        Some((Job::Update, _)) => "Updating…",
        None => available.as_deref().unwrap_or(&entry.repository),
    };
    let subtitle = line(subtitle, theme::light(11.0), theme::TEXT_MUTED, width);
    ui.painter()
        .galley(pos2(left, rect.top() + 29.0), subtitle, theme::TEXT_MUTED);
}

pub fn skeleton(ui: &mut egui::Ui, index: usize) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), egui::Sense::hover());
    let time = ui.input(|input| input.time) as f32;
    let wave = (time * 4.0 - index as f32 * 0.6).sin() * 0.5 + 0.5;
    let shade = Color32::from_white_alpha(8 + (wave * 18.0) as u8);
    let bar = |y: f32, w: f32, h: f32| Rect::from_min_size(rect.min + vec2(12.0, y), vec2(w, h));

    ui.painter()
        .rect_filled(rect, theme::RADIUS_MEDIUM, theme::dim(shade));
    ui.painter()
        .rect_filled(bar(11.0, 120.0, 12.0), theme::RADIUS_TINY, shade);
    ui.painter()
        .rect_filled(bar(31.0, 180.0, 9.0), theme::RADIUS_TINY, shade);
    ui.ctx().request_repaint();
}
