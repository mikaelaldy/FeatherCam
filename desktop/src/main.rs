#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() -> eframe::Result {
    use eframe::egui::ViewportBuilder;
    eframe::run_native(
        "FeatherCam",
        eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size([460.0, 740.0])
                .with_min_inner_size([400.0, 580.0])
                .with_icon(ui::window_icon()),
            ..Default::default()
        },
        Box::new(|context| Ok(Box::new(ui::Studio::new(&context.egui_ctx)))),
    )
}

#[cfg(not(windows))]
fn main() {
    eprintln!("FeatherCam requires Windows for the virtual webcam and studio window.");
}
