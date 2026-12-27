use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};

pub const TEXT: Color32 = Color32::WHITE;
pub const TEXT_ZWEX: Color32 = Color32::from_rgb(223, 223, 223);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(180, 180, 180);
pub const TEXT_ERROR: Color32 = Color32::from_rgb(255, 140, 140);
pub const TEXT_WARNING: Color32 = Color32::from_rgb(255, 214, 110);

pub const PANEL: Color32 = Color32::from_rgb(38, 24, 48);
pub const BUTTON_QUIET: Color32 = Color32::from_rgb(75, 57, 85);

pub const GREEN: Color32 = Color32::from_rgb(80, 220, 120);
pub const RED: Color32 = Color32::from_rgb(200, 55, 70);
pub const YELLOW: Color32 = Color32::from_rgb(220, 170, 40);
pub const BLUE: Color32 = Color32::from_rgb(70, 120, 230);

pub mod gradient {
    pub const TOP_LEFT: [f32; 3] = [50.0, 37.0, 70.0];
    pub const TOP_RIGHT: [f32; 3] = [27.0, 30.0, 52.0];
    pub const BOTTOM_LEFT: [f32; 3] = [33.0, 30.0, 58.0];
    pub const BOTTOM_RIGHT: [f32; 3] = [19.0, 21.0, 36.0];
    pub const GLOW: [f32; 3] = [58.0, 44.0, 86.0];
}

const LIGHT: &str = "inter-light";
const BOLD: &str = "inter-bold";

pub fn light(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(LIGHT.into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(BOLD.into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();

    for (name, bytes) in [
        (
            LIGHT,
            include_bytes!("assets/Inter_18pt-Light.ttf").as_slice(),
        ),
        (
            BOLD,
            include_bytes!("assets/Inter_18pt-Bold.ttf").as_slice(),
        ),
    ] {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));

        let mut family = vec![name.to_owned()];
        family.extend(fallback.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }

    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
}

const DIM: f32 = 0.50;

pub fn dim(color: Color32) -> Color32 {
    color.gamma_multiply(DIM)
}

pub const WINDOW_WIDTH: f32 = 400.0;
pub const WINDOW_HEIGHT: f32 = 700.0;

pub const PADDING: i8 = 8;
pub const CARD_PADDING: u8 = 8;

pub const RADIUS_LARGE: u8 = 22;
pub const RADIUS_MEDIUM: u8 = RADIUS_LARGE - PADDING as u8;
pub const RADIUS_SMALL: u8 = RADIUS_MEDIUM - CARD_PADDING;
pub const RADIUS_TINY: u8 = 4;
