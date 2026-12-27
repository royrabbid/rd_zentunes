#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod chrome;
mod covers;
mod list;
mod mixer;
mod paint;
mod stage;
mod tagger;

use eframe::egui;
use rd_zentunes::library;

fn main() -> eframe::Result {
    // Two copies writing the same library would lose each other's changes.
    let dir = library::data_dir();
    let lock = std::fs::create_dir_all(&dir).and_then(|()| std::fs::File::create(dir.join("lock")));
    if let Ok(f) = &lock
        && matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock))
    {
        eprintln!("rd_zentunes is already open.");
        rfd::MessageDialog::new().set_title("rd_zentunes").set_description("rd_zentunes is already open.").show();
        return Ok(());
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/rd_zentunes.png")).expect("the bundled icon is a valid PNG");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rd_zentunes")
            .with_app_id("rd_zentunes")
            .with_icon(icon)
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([860.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native("rd_zentunes", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
