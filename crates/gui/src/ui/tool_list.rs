use eframe::egui::{self, Color32};

use crate::tools::{SelfUpdate, Tools};
use crate::{assets, theme};

use super::card;
use super::widgets::paint_icon;

const BANNER_HEIGHT: f32 = 24.0;

enum Clicked {
    Update,
    Dismiss,
}

pub fn show(ui: &mut egui::Ui, tools: &mut Tools) {
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .corner_radius(theme::RADIUS_LARGE)
        .outer_margin(egui::Margin::same(theme::PADDING))
        .inner_margin(egui::Margin::same(theme::PADDING));

    egui::CentralPanel::default().frame(frame).show(ui, |ui| {
        self_update(ui, tools);
        notice(ui, tools);
        list(ui, tools);
    });
}

fn self_update(ui: &mut egui::Ui, tools: &mut Tools) {
    let ready = !tools.is_busy();
    let (message, update, dismissible) = match tools.self_update() {
        SelfUpdate::Hidden => return,
        SelfUpdate::Available(version) => {
            (format!("zwex {version} is available."), Some(ready), false)
        }
        SelfUpdate::Installing(version) => (format!("Updating to zwex {version}…"), None, false),
        SelfUpdate::Installed(version) => (
            format!("zwex {version} is installed. Restart zwex to use it."),
            None,
            true,
        ),
    };

    let style = (theme::YELLOW, theme::TEXT_WARNING);
    match banner(ui, style, &message, update, dismissible) {
        Some(Clicked::Update) => tools.install_self_update(ui.ctx()),
        Some(Clicked::Dismiss) => tools.dismiss_self_update(),
        None => {}
    }
}

fn notice(ui: &mut egui::Ui, tools: &mut Tools) {
    let Some(message) = tools.notice() else {
        return;
    };

    let style = (theme::RED, theme::TEXT_ERROR);
    if banner(ui, style, message, None, true).is_some() {
        tools.dismiss_notice();
    }
}

fn banner(
    ui: &mut egui::Ui,
    (accent, text_color): (Color32, Color32),
    message: &str,
    update: Option<bool>,
    dismissible: bool,
) -> Option<Clicked> {
    let mut clicked = None;
    let text = |value: &str, size| {
        egui::RichText::new(value)
            .font(theme::light(size))
            .color(text_color)
    };

    egui::Frame::new()
        .fill(theme::dim(accent))
        .corner_radius(theme::RADIUS_MEDIUM)
        .inner_margin(egui::Margin {
            left: 12,
            ..egui::Margin::same(theme::CARD_PADDING as i8)
        })
        .show(ui, |ui| {
            let size = egui::vec2(ui.available_width(), BANNER_HEIGHT);
            ui.set_width(size.x);

            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(size, layout, |ui| {
                if dismissible && close_button(ui, accent, text_color) {
                    clicked = Some(Clicked::Dismiss);
                }

                if let Some(enabled) = update
                    && update_button(ui, accent, enabled)
                {
                    clicked = Some(Clicked::Update);
                }

                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(text(message, 12.0)).wrap());
                });
            });
        });
    ui.add_space(6.0);

    clicked
}

fn update_button(ui: &mut egui::Ui, accent: Color32, enabled: bool) -> bool {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(BANNER_HEIGHT), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Update"));

    let lit = enabled && (response.hovered() || response.has_focus());
    if lit {
        ui.painter().rect_filled(rect, theme::RADIUS_SMALL, accent);
    }
    let color = if !enabled {
        theme::dim(accent)
    } else if lit {
        theme::TEXT
    } else {
        accent
    };
    paint_icon(ui, assets::UPDATE, rect.center(), 16.0, color);

    if enabled {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    } else {
        false
    }
}

fn close_button(ui: &mut egui::Ui, accent: Color32, color: Color32) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(BANNER_HEIGHT), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss"));

    let lit = response.hovered() || response.has_focus();
    if lit {
        ui.painter().rect_filled(rect, theme::RADIUS_SMALL, accent);
    }
    let color = if lit { theme::TEXT } else { color };
    paint_icon(ui, assets::CLOSE, rect.center(), 16.0, color);

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn list(ui: &mut egui::Ui, tools: &mut Tools) {
    let entries = tools.entries();
    let searching = tools.search.is_open();
    let loading = searching && tools.search.is_loading();
    let mut chosen = None;

    style_scrollbar(ui);

    let bar_area = ui
        .available_rect_before_wrap()
        .shrink2(egui::vec2(0.0, f32::from(theme::RADIUS_MEDIUM)));

    let output = egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .scroll_bar_rect(bar_area)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;

            for entry in &entries {
                if let Some(action) = card::show(ui, entry) {
                    chosen = Some((entry, action));
                }
            }

            if loading {
                let count = if entries.is_empty() { 6 } else { 2 };
                for index in 0..count {
                    card::skeleton(ui, index);
                }
            } else if entries.is_empty() {
                let text = if searching {
                    "No tools found."
                } else {
                    "No tools installed. Use search to find some."
                };
                ui.add_space(f32::from(theme::PADDING));
                ui.vertical_centered(|ui| {
                    ui.colored_label(theme::TEXT_MUTED, text);
                });
            }
        });
    round_corners(ui, output.inner_rect);

    if let Some((entry, action)) = chosen {
        tools.perform(ui.ctx(), entry, action);
    }
}

fn style_scrollbar(ui: &mut egui::Ui) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();

    let visuals = ui.visuals_mut();
    visuals.extreme_bg_color = Color32::from_white_alpha(18);
    visuals.widgets.inactive.bg_fill = theme::TEXT_MUTED;
    visuals.widgets.hovered.bg_fill = theme::TEXT;
    visuals.widgets.active.bg_fill = theme::TEXT;
}

fn round_corners(ui: &egui::Ui, rect: egui::Rect) {
    let radius = theme::RADIUS_MEDIUM;
    ui.painter().with_clip_rect(rect).rect_stroke(
        rect,
        radius,
        egui::Stroke::new(f32::from(radius), theme::PANEL),
        egui::StrokeKind::Outside,
    );
}
