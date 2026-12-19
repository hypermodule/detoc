#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aes_keys;
mod app;
mod icons;
mod job;
mod pack_tab;
mod tree;
mod unpack_tab;
mod widgets;

use app::App;
use eframe::{NativeOptions, Result};
use egui::{Theme, ViewportBuilder};

fn main() -> Result {
    let native_options = NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(concat!("detoc v", env!("CARGO_PKG_VERSION")))
            .with_inner_size([1080.0, 680.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "detoc",
        native_options,
        Box::new(|cc| {
            cc.egui_ctx.set_theme(Theme::Light);
            Ok(Box::new(App::new(&cc.egui_ctx)))
        }),
    )
}
