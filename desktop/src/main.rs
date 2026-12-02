#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod single_instance;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() -> eframe::Result {
    use eframe::egui::ViewportBuilder;
    let Some(mut instance) = single_instance::SingleInstance::acquire()
        .map_err(|error| eframe::Error::AppCreation(Box::new(error)))?
    else {
        return Ok(());
    };

    eframe::run_native(
        "FeatherCam",
        eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size([960.0, 670.0])
                .with_min_inner_size([400.0, 580.0])
                .with_icon(ui::window_icon()),
            ..Default::default()
        },
        Box::new(|context| {
            let show_requested = instance.watch_for_show_requests(context.egui_ctx.clone())?;
            Ok(Box::new(ui::Studio::new(&context.egui_ctx, show_requested)))
        }),
    )
}

#[cfg(not(windows))]
fn main() {
    eprintln!("FeatherCam requires Windows for the virtual webcam and studio window.");
}
