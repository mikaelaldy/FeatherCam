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

    feathercam_desktop::diagnostics::init();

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
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let RawWindowHandle::Win32(window) = context.window_handle()?.as_raw() else {
                return Err("Expected a Win32 studio window".into());
            };
            let hwnd = window.hwnd.get();
            let show_requested =
                instance.watch_for_show_requests(context.egui_ctx.clone(), hwnd)?;
            Ok(Box::new(ui::Studio::new(
                &context.egui_ctx,
                show_requested,
                hwnd,
            )))
        }),
    )
}

#[cfg(not(windows))]
fn main() {
    eprintln!("FeatherCam requires Windows for the virtual webcam and studio window.");
}

#[cfg(windows)]
fn wake_studio(hwnd: isize, show: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, SW_RESTORE, ShowWindowAsync, WM_PAINT,
    };
    // Hidden windows may never receive the normal invalidation-driven repaint.
    // Post a paint message so winit drains queued actions even in tray mode.
    unsafe {
        if show {
            ShowWindowAsync(hwnd as _, SW_RESTORE);
        }
        PostMessageW(hwnd as _, WM_PAINT, 0, 0);
    }
}
