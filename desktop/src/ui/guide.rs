use super::{copy_command, widgets::*};
use eframe::egui::{self, Context, Frame, ScrollArea, Ui};
use feathercam_desktop::transport::TransportMode;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum GuideTab {
    Usb,
    Wifi,
    Webcam,
}

impl From<TransportMode> for GuideTab {
    fn from(mode: TransportMode) -> Self {
        match mode {
            TransportMode::Usb => Self::Usb,
            TransportMode::Wifi => Self::Wifi,
        }
    }
}

pub(super) fn show_guide(ctx: &Context, open: &mut Option<GuideTab>) {
    let Some(tab) = open.as_mut() else {
        return;
    };
    let bounds = ctx.screen_rect();
    let modal = egui::Modal::new(egui::Id::new("setup-guide"))
        .frame(
            Frame::new()
                .fill(SURFACE)
                .stroke(LINE)
                .corner_radius(10)
                .inner_margin(16),
        )
        .show(ctx, |ui| {
            ui.set_width((bounds.width() - 56.0).min(490.0));
            ui.label(title("Setup guide"));
            ui.horizontal(|ui| {
                track(ui, |ui| {
                    for (page, name) in [
                        (GuideTab::Usb, "USB"),
                        (GuideTab::Wifi, "Wi-Fi"),
                        (GuideTab::Webcam, "Webcam & tips"),
                    ] {
                        if button(ui, name, ButtonStyle::Segment(*tab == page)).clicked() {
                            *tab = page;
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ScrollArea::vertical()
                .id_salt(*tab)
                .max_height((bounds.height() - 160.0).min(360.0))
                .auto_shrink([false, true])
                .show(ui, |ui| match tab {
                    GuideTab::Usb => show_usb(ui),
                    GuideTab::Wifi => show_wifi(ui),
                    GuideTab::Webcam => show_webcam(ui),
                });
            ui.add_space(4.0);
            right(ui, |ui| {
                if button(ui, "Close", ButtonStyle::Secondary).clicked() {
                    ui.close();
                }
            });
        });
    if modal.should_close() {
        *open = None;
    }
}

fn show_usb(ui: &mut Ui) {
    section(
        ui,
        "On your phone",
        "Open Settings → About phone and tap Build number seven times. Open Developer options \
         and turn on USB debugging. Plug in a USB data cable, unlock your phone, and tap Allow \
         when asked to authorize USB debugging.",
    );
    ui.add_space(6.0);
    section(
        ui,
        "On Windows",
        "Install Android Platform Tools (adb). FeatherCam checks PATH, the platform-tools folder \
         under ANDROID_HOME or ANDROID_SDK_ROOT, %LOCALAPPDATA%\\Android\\Sdk\\platform-tools, \
         and Scoop's adb and android-clt folders.",
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(label("scoop install adb"));
        copy_command(ui, "scoop install adb");
    });
    ui.add_space(6.0);
    section(
        ui,
        "Connect",
        "Tap Start camera on your phone. In FeatherCam on Windows, select USB, choose your phone \
         and click Connect. Click Refresh if your phone is missing.",
    );
}

fn show_wifi(ui: &mut Ui) {
    section(
        ui,
        "On your phone",
        "Put your phone and PC on the same local network, then tap Start camera. \
         Wi-Fi works without USB debugging or adb.",
    );
    ui.add_space(6.0);
    section(
        ui,
        "On Windows",
        "Select Wi-Fi in FeatherCam and pick your phone from Nearby phones. If it doesn't appear, \
         enter the address shown on your phone, such as 192.168.1.20:47470. Click Connect.",
    );
}

fn show_webcam(ui: &mut Ui) {
    section(
        ui,
        "Choose FeatherCam as your camera",
        "In OBS Studio, add a Video Capture Device source and select FeatherCam. \
         In Zoom, Discord, or your browser, select FeatherCam in the app's camera settings.",
    );
    ui.add_space(6.0);
    section(
        ui,
        "Record in portrait",
        "Select Portrait under Orientation & framing. The default webcam output fits portrait \
         into a landscape frame with side bars. Enable Request native portrait webcam only if \
         your recording app can open a 9:16 DirectShow input.",
    );
    ui.add_space(6.0);
    section(
        ui,
        "Phone blackout and system tray",
        "Use Phone blackout to dim the screen and reduce screen heat. Double-tap your phone to \
         wake it. Close the Windows window during a session to move FeatherCam to the system tray. \
         This pauses desktop preview rendering while the webcam keeps running.",
    );
    ui.add_space(6.0);
    section(
        ui,
        "Troubleshoot a connection",
        "Open FeatherCam → Diagnostics to check the connection, decoder, and USB devices or copy the report.",
    );
}

fn section(ui: &mut Ui, name: &str, instructions: &str) {
    heading(ui, name);
    ui.add(egui::Label::new(body(instructions)).wrap());
}
