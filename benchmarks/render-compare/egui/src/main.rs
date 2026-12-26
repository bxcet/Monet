#![windows_subsystem = "windows"]
#[path = "../../common/scene.rs"]
mod s;

use std::{sync::Arc, time::Instant};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId};

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn rect(p: &egui::Painter, (x, y, w, h, r): s::R, color: Color32) {
    let area = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
    p.rect_filled(area, CornerRadius::same(r as u8), color);
}

struct App {
    start: Instant,
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        rgb(s::BG).to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let t = self.start.elapsed();
        for i in 0..s::BUTTONS {
            let (x, y, w, h, _) = s::button(i);
            let area = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
            let hovered = ui.interact(area, ui.id().with(i), egui::Sense::click()).hovered();
            rect(ui.painter(), s::button(i), rgb(s::SURFACE));
            if hovered {
                rect(ui.painter(), s::button(i), Color32::from_white_alpha((s::HOVER_ALPHA * 255.0) as u8));
            }
        }
        let p = ui.painter();
        rect(p, s::PILL, rgb(s::PRIMARY));
        rect(p, s::widget(t), rgb(s::SURFACE));
        for (label, x) in s::LABELS {
            let pos = egui::pos2(x, s::H / 2.0);
            p.text(pos, egui::Align2::LEFT_CENTER, label, FontId::proportional(s::FONT_SIZE), rgb(s::ON));
        }
        if t < s::ANIM {
            ui.ctx().request_repaint();
        }
    }
}

fn main() -> eframe::Result {
    std::thread::spawn(|| {
        std::thread::sleep(s::lifetime());
        std::process::exit(0);
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_position([0.0, 0.0])
            .with_inner_size([s::W, s::H]),
        ..Default::default()
    };
    eframe::run_native(
        "bench-egui",
        options,
        Box::new(|cc| {
            // System Segoe UI only, no bundled fonts.
            let mut fonts = FontDefinitions::empty();
            let data = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf")?;
            fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(data)));
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.insert(family, vec!["segoe".into()]);
            }
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(App { start: Instant::now() }))
        }),
    )
}
