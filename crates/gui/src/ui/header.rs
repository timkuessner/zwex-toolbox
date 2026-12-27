use eframe::egui;

use crate::{assets, theme};

use super::widgets::icon_button;

const HEIGHT: f32 = 80.0;
const LOGO_SIZE: f32 = 30.0;

pub fn show(ui: &mut egui::Ui) {
    let margin = egui::Margin::symmetric(2 * theme::PADDING, 15);

    egui::Panel::top("header")
        .exact_size(HEIGHT)
        .show_separator_line(false)
        .frame(egui::Frame::new().inner_margin(margin))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;

                ui.add(
                    egui::Image::from_bytes(assets::LOGO.uri, assets::LOGO.bytes)
                        .fit_to_exact_size(egui::Vec2::splat(LOGO_SIZE)),
                );
                title(ui);

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    icon_button(ui, assets::SETTINGS, "Settings", 18.0, false);
                });
            });
        });
}

fn title(ui: &mut egui::Ui) {
    ui.vertical(|ui| {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = -2.0;

        let line = |text: &str, font, color| egui::RichText::new(text).font(font).color(color);
        ui.label(line("ZWEX", theme::light(12.0), theme::TEXT_ZWEX));
        ui.label(line("Toolbox", theme::bold(20.0), theme::TEXT));
    });
}
