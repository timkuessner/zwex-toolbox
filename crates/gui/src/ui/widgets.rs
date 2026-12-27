use eframe::egui::{self, Color32, Rect, Response};

use crate::assets::Icon;
use crate::theme;

pub const ICON_BUTTON: f32 = 32.0;

pub fn paint_icon(ui: &egui::Ui, icon: Icon, center: egui::Pos2, size: f32, color: Color32) {
    egui::Image::from_bytes(icon.uri, icon.bytes)
        .tint(color)
        .paint_at(ui, Rect::from_center_size(center, egui::Vec2::splat(size)));
}

pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    size: f32,
    active: bool,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(ICON_BUTTON), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));

    let lit = active || response.hovered() || response.has_focus();
    let color = if lit { theme::TEXT } else { theme::TEXT_MUTED };
    paint_icon(ui, icon, rect.center(), size, color);

    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn paint_progress(ui: &egui::Ui, rect: Rect, progress: f32, color: Color32) {
    if progress > 0.0 {
        let mut revealed = rect;
        revealed.set_width(rect.width() * progress);
        ui.painter()
            .with_clip_rect(revealed.intersect(ui.clip_rect()))
            .rect_filled(rect, theme::RADIUS_SMALL, color);
    }
}
