use eframe::egui::{self, Color32};

use crate::theme::gradient::*;

const CELLS: u32 = 32;
const GLOW_CENTER: egui::Vec2 = egui::vec2(0.65, 0.3);
const GLOW_RADIUS: f32 = 0.7;

pub fn paint(painter: &egui::Painter, rect: egui::Rect) {
    let mut mesh = egui::Mesh::default();

    for y in 0..=CELLS {
        for x in 0..=CELLS {
            let u = x as f32 / CELLS as f32;
            let v = y as f32 / CELLS as f32;
            let pos = egui::pos2(egui::lerp(rect.x_range(), u), egui::lerp(rect.y_range(), v));
            mesh.colored_vertex(pos, color_at(u, v));
        }
    }

    for y in 0..CELLS {
        for x in 0..CELLS {
            let i = y * (CELLS + 1) + x;
            let below = i + CELLS + 1;
            mesh.add_triangle(i, i + 1, below + 1);
            mesh.add_triangle(i, below + 1, below);
        }
    }

    painter.add(egui::Shape::mesh(mesh));
}

fn color_at(u: f32, v: f32) -> Color32 {
    let top = mix(TOP_LEFT, TOP_RIGHT, ease(u));
    let bottom = mix(BOTTOM_LEFT, BOTTOM_RIGHT, ease(u));
    let base = mix(top, bottom, ease(v));

    let distance = (egui::vec2(u, v) - GLOW_CENTER).length();
    let strength = ease((1.0 - distance / GLOW_RADIUS).clamp(0.0, 1.0));
    let [r, g, b] = mix(base, GLOW, strength).map(|channel| channel.round() as u8);

    Color32::from_rgb(r, g, b)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| egui::lerp(a[i]..=b[i], t))
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}
