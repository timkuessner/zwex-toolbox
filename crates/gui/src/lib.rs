mod app;
mod assets;
mod theme;
mod tools;
mod ui;

use eframe::egui;

use crate::app::App;

pub use eframe::Error;

const APP_ID: &str = "com.timkuessner.zwex";
const SIZE: [f32; 2] = [theme::WINDOW_WIDTH, theme::WINDOW_HEIGHT];

pub fn run() -> Result<(), Error> {
    let options = eframe::NativeOptions {
        viewport: viewport(),
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        APP_ID,
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            theme::install(&cc.egui_ctx);

            Ok(Box::new(App::default()))
        }),
    )
}

fn viewport() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_app_id(APP_ID)
        .with_title("zwex")
        .with_icon(
            eframe::icon_data::from_png_bytes(include_bytes!("assets/zwex.png"))
                .expect("zwex.png is a valid PNG"),
        )
        .with_inner_size(SIZE)
        .with_min_inner_size(SIZE)
        .with_max_inner_size(SIZE)
        .with_resizable(false)
}
