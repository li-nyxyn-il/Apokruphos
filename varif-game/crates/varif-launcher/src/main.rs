//! Entry point for the Apokruphos desktop launcher hub.
//!
//! Run from `varif-game/` with:
//!
//! ```sh
//! cargo launcher
//! ```
//!
//! Or build a standalone executable with:
//!
//! ```sh
//! cargo build --release -p varif-launcher
//! ```

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use varif_launcher::app::LauncherApp;
use varif_launcher::palette::window_icon;

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Apokruphos")
        .with_inner_size([980.0, 720.0])
        .with_min_inner_size([760.0, 540.0]);
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Apokruphos",
        options,
        Box::new(|cc| Ok(Box::new(LauncherApp::new(cc)))),
    )
}
