use eframe::egui::{self, Color32};

use crate::theme;
use crate::tools::{Job, Tools};

const WIDTH: f32 = 280.0;
const BUTTON_HEIGHT: f32 = 32.0;

pub fn show(ctx: &egui::Context, tools: &mut Tools) {
    let Some(pending) = tools.confirmation() else {
        return;
    };

    let name = &pending.name;
    let repository = &pending.repository;
    let by_owner = owner(repository)
        .map(|owner| format!(" by {owner}"))
        .unwrap_or_default();

    let (verb, accent) = match pending.job {
        Job::Remove => ("Delete", theme::RED),
        Job::Run => ("Run", theme::GREEN),
        Job::Install => ("Install", theme::BLUE),
        Job::Update => ("Update", theme::YELLOW),
    };

    let removing = pending.job == Job::Remove;
    let (title, message, message_color) = if removing {
        (
            format!("Delete {name}?"),
            "This also deletes the tool's saved data.".to_owned(),
            theme::TEXT_MUTED,
        )
    } else {
        let extra = match pending.job {
            Job::Install | Job::Update => {
                " It may run additional code, such as post-installation or build scripts."
            }
            _ => "",
        };
        (
            format!("{verb} {name}{by_owner}?"),
            format!("This tool is unverified: the ZWEX team has not reviewed it.{extra}"),
            theme::TEXT_WARNING,
        )
    };

    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .corner_radius(theme::RADIUS_LARGE)
        .inner_margin(egui::Margin::same(
            theme::PADDING + theme::CARD_PADDING as i8,
        ));

    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("confirm_tool"))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            let text =
                |value: &str, font, color| egui::RichText::new(value).font(font).color(color);

            ui.label(text(&title, theme::bold(16.0), theme::TEXT));
            ui.add_space(6.0);
            ui.label(text(&message, theme::light(12.0), message_color));
            if !removing {
                ui.add_space(6.0);
                ui.label(text(repository, theme::light(11.0), theme::TEXT_MUTED));
            }
            ui.add_space(14.0);

            ui.horizontal(|ui| {
                let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                if dialog_button(ui, width, "Cancel", theme::BUTTON_QUIET) {
                    answer = Some(false);
                }
                if dialog_button(ui, width, verb, accent) {
                    answer = Some(true);
                }
            });
        });

    if modal.should_close() {
        answer = Some(false);
    }
    if let Some(approved) = answer {
        tools.confirm(ctx, approved);
    }
}

fn owner(repository: &str) -> Option<&str> {
    repository.trim_end_matches('/').rsplit('/').nth(1)
}

fn dialog_button(ui: &mut egui::Ui, width: f32, label: &str, color: Color32) -> bool {
    let size = egui::vec2(width, BUTTON_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));

    let lit = response.hovered() || response.has_focus();
    let fill = if lit { color } else { theme::dim(color) };
    ui.painter().rect_filled(rect, theme::RADIUS_SMALL, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        theme::light(13.0),
        theme::TEXT,
    );

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
