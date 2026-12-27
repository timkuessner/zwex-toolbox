use eframe::egui;

use crate::theme;
use crate::tools::Tools;

use super::search_bar;

const HEIGHT: f32 = 55.0;
const UNDERLINE_HEIGHT: f32 = 2.0;
const UNDERLINE_GAP: f32 = 3.0;

#[derive(Default, Clone, Copy, PartialEq)]
pub enum Tab {
    #[default]
    Home,
    MyTools,
}

const TABS: [(Tab, &str); 2] = [(Tab::Home, "Home"), (Tab::MyTools, "My Tools")];

pub fn show(ui: &mut egui::Ui, selected: &mut Tab, tools: &mut Tools) {
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .corner_radius(theme::RADIUS_LARGE)
        .outer_margin(egui::Margin {
            bottom: 0,
            ..egui::Margin::same(theme::PADDING)
        })
        .inner_margin(egui::Margin {
            left: theme::PADDING,
            right: theme::PADDING,
            top: 4,
            bottom: 6,
        });

    egui::Panel::top("toolbar")
        .exact_size(HEIGHT)
        .show_separator_line(false)
        .frame(frame)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                tabs(ui, selected, tools);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    search_bar::show(ui, tools);
                });
            });
        });
}

fn tabs(ui: &mut egui::Ui, selected: &mut Tab, tools: &mut Tools) {
    let mut underline = egui::Rect::NOTHING;

    for (tab, name) in TABS {
        let (response, text_rect) = tab_button(ui, name, *selected == tab);
        if response.clicked() {
            *selected = tab;
            tools.close_search();
        }
        if *selected == tab {
            underline = text_rect;
        }
    }

    let id = ui.scope_id().with("tab_underline");
    let animate =
        |salt: &str, value: f32| ui.ctx().animate_value_with_time(id.with(salt), value, 0.12);
    let x = animate("x", underline.left());
    let width = animate("width", underline.width());

    let rect = egui::Rect::from_min_size(
        egui::pos2(x, underline.bottom() + UNDERLINE_GAP),
        egui::vec2(width, UNDERLINE_HEIGHT),
    );
    ui.painter()
        .rect_filled(rect, UNDERLINE_HEIGHT / 2.0, theme::TEXT);
}

fn tab_button(ui: &mut egui::Ui, name: &str, selected: bool) -> (egui::Response, egui::Rect) {
    let galley = ui.painter().layout_no_wrap(
        name.to_owned(),
        theme::light(13.0),
        egui::Color32::PLACEHOLDER,
    );
    let size = galley.size() + egui::vec2(24.0, 12.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));

    let color = if selected || response.hovered() || response.has_focus() {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let text_rect = egui::Align2::CENTER_CENTER.align_size_within_rect(galley.size(), rect);
    ui.painter().galley(text_rect.min, galley, color);

    (
        response.on_hover_cursor(egui::CursorIcon::PointingHand),
        text_rect,
    )
}
