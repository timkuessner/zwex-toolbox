use eframe::egui;

use crate::tools::Tools;
use crate::{assets, theme};

use super::widgets::{icon_button, paint_icon};

const FIELD: egui::Vec2 = egui::vec2(160.0, 24.0);

pub fn show(ui: &mut egui::Ui, tools: &mut Tools) {
    let open = tools.search.is_open();
    let shown = ui
        .ctx()
        .animate_bool_with_time(egui::Id::unique("search_width"), open, 0.2);

    let field = (shown > 0.0).then(|| {
        let size = egui::vec2(FIELD.x * shown, FIELD.y);
        ui.allocate_exact_size(size, egui::Sense::hover()).0
    });

    let label = if open { "Close search" } else { "Search" };
    let button = icon_button(ui, assets::SEARCH, label, 16.0, open);
    let clicked = button.clicked();

    let mut closed = false;
    if let Some(rect) = field {
        text_field(ui, rect, tools);
        closed = open && close_button(ui, rect);
    }

    let escaped = open
        && tools.confirmation().is_none()
        && ui.input(|input| input.key_pressed(egui::Key::Escape));

    if closed || escaped || (clicked && open) {
        tools.close_search();
    } else if clicked {
        tools.open_search(ui.ctx());
        ui.memory_mut(|memory| memory.request_focus(field_id()));
        ui.ctx().request_repaint();
    }
}

fn field_id() -> egui::Id {
    egui::Id::unique("search_field")
}

fn text_field(ui: &mut egui::Ui, rect: egui::Rect, tools: &mut Tools) {
    let open = tools.search.is_open();
    let edit = egui::TextEdit::singleline(&mut tools.search.query)
        .id(field_id())
        .interactive(open)
        .frame(egui::Frame::NONE)
        .font(theme::light(13.0))
        .hint_text(egui::RichText::new("Search tools").font(theme::light(13.0)))
        .align(egui::Align2::LEFT_CENTER)
        .text_color(theme::TEXT);

    let mut text_rect = rect;
    text_rect.max.x = (rect.max.x - rect.height()).max(rect.min.x);

    ui.visuals_mut().text_cursor.stroke.color = theme::TEXT;
    ui.visuals_mut().weak_text_color = Some(theme::TEXT_MUTED);
    if ui.put(text_rect, edit).changed() {
        tools.query_edited(ui.input(|input| input.time));
    }

    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(2.0, theme::TEXT),
    );
}

fn close_button(ui: &mut egui::Ui, field: egui::Rect) -> bool {
    let size = egui::Vec2::splat(field.height());
    let rect = egui::Rect::from_min_size(field.right_top() - egui::vec2(size.x, 0.0), size);
    let response = ui.interact(rect, egui::Id::unique("search_close"), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close search"));

    let lit = response.hovered() || response.has_focus();
    let color = if lit { theme::TEXT } else { theme::TEXT_MUTED };
    paint_icon(ui, assets::CLOSE, rect.center(), 14.0, color);

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
