//! GoLoGo: a turtle-graphics language with a canvas, a code editor and SVG
//! animation export.

mod app;
mod editing;
mod examples;
mod view;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    // `gologo my_program.glg` opens (and runs) that program at startup.
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("GoLoGo")
            .with_app_id("gologo")
            .with_maximized(true)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "GoLoGo",
        options,
        Box::new(move |cc| Ok(Box::new(app::GoLoGoApp::new(cc, initial_file)))),
    )
}
