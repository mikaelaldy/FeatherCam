use super::{Studio, copy_command, driver, widgets::*};
use eframe::egui::{self, Context, Frame, ScrollArea, Ui};
use feathercam_desktop::transport::{ConnectionState, Snapshot, TransportMode};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepId {
    Adb,
    Driver,
    Decoder,
    UsbDebug,
    StartCamera,
    UseWebcam,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepState {
    Done,
    Current,
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Step {
    pub id: StepId,
    pub title: &'static str,
    pub state: StepState,
    pub detail: String,
    pub command: Option<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Checklist {
    pub steps: Vec<Step>,
}

impl Checklist {
    pub fn done(&self) -> usize {
        self.steps
            .iter()
            .filter(|step| step.state == StepState::Done)
            .count()
    }

    pub fn total(&self) -> usize {
        self.steps.len()
    }
}

/// Live USB setup progress derived only from what FeatherCam can actually verify.
pub(super) fn usb_checklist(snapshot: &Snapshot) -> Checklist {
    let telemetry = &snapshot.telemetry;
    let adb = telemetry.adb_available;
    let adb_done = adb == Some(true);
    let adb_detail = if adb_done {
        snapshot.adb_path.as_ref().map_or_else(
            || "ADB is available.".into(),
            |path| format!("ADB found at {}.", path.display()),
        )
    } else if adb == Some(false) {
        "USB mode uses Android Platform Tools (adb). FeatherCam can download it for you, or you can install it yourself:".into()
    } else {
        "Checking PATH, the Android SDK, and Scoop folders for ADB.".into()
    };

    let driver_done = telemetry.driver_registered;
    let native = telemetry.native_decoder_available;
    let ffmpeg = telemetry.ffmpeg_available;
    let decoder_done = native == Some(true) || ffmpeg == Some(true);
    let decoder_checking = !decoder_done && (native.is_none() || ffmpeg.is_none());
    let decoder_detail = if native == Some(true) {
        "Windows Media Foundation is ready.".into()
    } else if ffmpeg == Some(true) {
        "FFmpeg is ready.".into()
    } else if decoder_checking {
        "Checking what this PC can use to decode video.".into()
    } else {
        "Windows Media Foundation is not available on this PC. Install FFmpeg with winget:".into()
    };

    let ready_phone = snapshot.usb_devices.iter().find(|device| device.is_ready());
    let usb_done = ready_phone.is_some();
    let usb_detail = if let Some(device) = ready_phone {
        format!("{} is connected and authorized over USB.", device.label)
    } else if let Some(device) = snapshot.usb_devices.first() {
        format!("{}: {}", device.label, device.guidance())
    } else if adb == Some(true)
        && let Some(error) = &snapshot.usb_error
    {
        error.clone()
    } else {
        "On your phone, open Settings → About phone and tap Build number seven times. \
         Turn on USB debugging in Developer options. Plug in with a USB data cable, \
         unlock the phone, and tap Allow."
            .into()
    };

    let connected = telemetry.connection_state == ConnectionState::Connected;
    let camera_detail = match telemetry.connection_state {
        ConnectionState::Connected => {
            "The phone camera is streaming to FeatherCam over USB.".into()
        }
        ConnectionState::Connecting => {
            "Waiting for the phone. Open FeatherCam on your phone and tap Start camera.".into()
        }
        ConnectionState::Reconnecting => {
            "Reconnecting to the phone. Keep FeatherCam open and Start camera running.".into()
        }
        ConnectionState::Disconnected if usb_done => {
            "Open FeatherCam on your phone and tap Start camera, then connect to it.".into()
        }
        ConnectionState::Disconnected => "Connect your phone first.".into(),
    };

    let webcam_done = telemetry.vcam_consumer_connected;
    let webcam_detail = if webcam_done {
        "FeatherCam is live in a recording app.".into()
    } else {
        "In OBS, add a Video Capture Device source and choose FeatherCam. In Zoom, Discord, \
         or your browser, pick FeatherCam as the camera."
            .into()
    };

    let mut steps = vec![
        Step {
            id: StepId::Adb,
            title: "Install ADB on this PC",
            state: StepState::Pending,
            detail: adb_detail,
            command: (adb == Some(false)).then_some("winget install --id Google.PlatformTools -e"),
        },
        Step {
            id: StepId::Driver,
            title: "Install the virtual webcam driver",
            state: StepState::Pending,
            detail: if driver_done {
                "The FeatherCam virtual webcam is registered.".into()
            } else {
                "Register the FeatherCam webcam filter once. Windows asks for Administrator approval."
                    .into()
            },
            command: None,
        },
        Step {
            id: StepId::Decoder,
            title: "Install a video decoder",
            state: StepState::Pending,
            detail: decoder_detail,
            command: (!decoder_done && !decoder_checking).then_some("winget install Gyan.FFmpeg"),
        },
        Step {
            id: StepId::UsbDebug,
            title: "Turn on USB debugging and plug in your phone",
            state: StepState::Pending,
            detail: usb_detail,
            command: None,
        },
        Step {
            id: StepId::StartCamera,
            title: "Start the phone camera and connect",
            state: StepState::Pending,
            detail: camera_detail,
            command: None,
        },
        Step {
            id: StepId::UseWebcam,
            title: "Choose FeatherCam in your recording app",
            state: StepState::Pending,
            detail: webcam_detail,
            command: None,
        },
    ];
    let done = [
        adb_done,
        driver_done,
        decoder_done,
        usb_done,
        connected,
        webcam_done,
    ];
    let mut found_current = false;
    for (step, done) in steps.iter_mut().zip(done) {
        if done {
            step.state = StepState::Done;
        } else if !found_current {
            step.state = StepState::Current;
            found_current = true;
        }
    }
    Checklist { steps }
}

/// Compact progress row shown in the inspector while USB setup is incomplete.
pub(super) fn show_usb_progress(ui: &mut Ui, snapshot: &Snapshot) -> bool {
    let checklist = usb_checklist(snapshot);
    let done = checklist.done();
    let total = checklist.total();
    if done == total {
        return false;
    }
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(label(format!("USB setup · {done} of {total} ready")).color(INK));
        right(ui, |ui| {
            if button(ui, "View steps", ButtonStyle::SegmentAction).clicked() {
                clicked = true;
            }
        });
    });
    bar(ui, done as f32 / total as f32, SAGE);
    ui.add_space(4.0);
    clicked
}

pub(super) fn show_guide(ctx: &Context, studio: &mut Studio, snapshot: &Snapshot) {
    let Some(mut tab) = studio.guide_tab else {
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
            ui.set_width((bounds.width() - 56.0).clamp(260.0, 500.0));
            ui.label(title("Setup guide"));
            ui.horizontal(|ui| {
                track(ui, |ui| {
                    for (page, name) in [
                        (GuideTab::Usb, "USB"),
                        (GuideTab::Wifi, "Wi-Fi"),
                        (GuideTab::Webcam, "Webcam & tips"),
                    ] {
                        if button(ui, name, ButtonStyle::Segment(tab == page)).clicked() {
                            tab = page;
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ScrollArea::vertical()
                .id_salt(tab)
                .max_height((bounds.height() - 190.0).clamp(200.0, 440.0))
                .auto_shrink([false, true])
                .show(ui, |ui| match tab {
                    GuideTab::Usb => show_usb(ui, studio, snapshot),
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
        studio.guide_tab = None;
    } else {
        studio.guide_tab = Some(tab);
    }
}

fn show_usb(ui: &mut Ui, studio: &mut Studio, snapshot: &Snapshot) {
    let checklist = usb_checklist(snapshot);
    let done = checklist.done();
    let total = checklist.total();
    ui.horizontal(|ui| {
        ui.label(body(format!("{done} of {total} ready")).family(weight()));
        right(ui, |ui| {
            let status = if done == total {
                label("USB is ready").color(SAGE)
            } else {
                label("Steps update as you go")
            };
            ui.label(status);
        });
    });
    ui.add_space(4.0);
    bar(ui, done as f32 / total as f32, SAGE);
    ui.add_space(10.0);
    for (index, step) in checklist.steps.iter().enumerate() {
        if index > 0 {
            ui.add_space(10.0);
        }
        show_step(ui, studio, snapshot, step);
    }
}

fn show_step(ui: &mut Ui, studio: &mut Studio, snapshot: &Snapshot, step: &Step) {
    ui.horizontal_top(|ui| {
        step_marker(ui, step.state);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let title_color = match step.state {
                StepState::Pending => MUTED,
                _ => INK,
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(body(step.title).color(title_color).family(weight()));
                match step.state {
                    StepState::Done => {
                        ui.label(label("Ready").color(SAGE));
                    }
                    StepState::Current => {
                        ui.label(label("Next step").color(INK));
                    }
                    StepState::Pending => {}
                }
            });
            match step.state {
                StepState::Done => {
                    ui.add(egui::Label::new(label(step.detail.as_str())).wrap());
                }
                StepState::Current => {
                    ui.add(egui::Label::new(label(step.detail.as_str()).color(INK)).wrap());
                    match step.id {
                        StepId::Adb => {
                            if step.command.is_some() {
                                show_adb_action(ui, studio);
                            }
                        }
                        StepId::Driver => show_driver_action(ui, studio),
                        StepId::Decoder => {
                            if let Some(command) = step.command {
                                command_row(ui, command);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(label("Or with Scoop:"));
                                    ui.label(label("scoop install ffmpeg"));
                                    copy_command(ui, "scoop install ffmpeg");
                                });
                                ui.label(label("Restart FeatherCam after installing FFmpeg."));
                            }
                        }
                        StepId::UsbDebug => {
                            if button(ui, "Scan again", ButtonStyle::Secondary).clicked() {
                                studio.receiver.refresh_usb();
                            }
                        }
                        StepId::StartCamera => {
                            if let Some(error) = studio.connection_issue(snapshot) {
                                ui.add(egui::Label::new(label(error).color(INK)).wrap());
                            }
                            let ready = snapshot.usb_devices.iter().any(|device| device.is_ready());
                            if ready
                                && snapshot.telemetry.connection_state
                                    == ConnectionState::Disconnected
                                && button(ui, "Connect", ButtonStyle::Primary).clicked()
                            {
                                studio.connect(snapshot);
                            }
                        }
                        StepId::UseWebcam => {}
                    }
                }
                StepState::Pending => {}
            }
        });
    });
}

fn command_row(ui: &mut Ui, command: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label(command));
        copy_command(ui, command);
    });
}

fn show_adb_action(ui: &mut Ui, studio: &mut Studio) {
    if studio.adb_installing() {
        ui.label(label("Downloading Android Platform Tools from Google..."));
    } else if button(ui, "Install ADB", ButtonStyle::Primary)
        .on_hover_text("Download Google's official Platform Tools into FeatherCam's folder")
        .clicked()
    {
        studio.start_adb_install();
    }
    if let Some(error) = &studio.adb_install_error {
        ui.add(egui::Label::new(label(error.as_str()).color(INK)).wrap());
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(label("Or install it yourself:"));
        ui.label(label("winget install --id Google.PlatformTools -e"));
        copy_command(ui, "winget install --id Google.PlatformTools -e");
    });
    command_row(ui, "scoop install adb");
}

fn show_driver_action(ui: &mut Ui, studio: &mut Studio) {
    ui.horizontal_wrapped(|ui| {
        if let Some(script) = &studio.installer
            && button(ui, "Install driver", ButtonStyle::Primary).clicked()
        {
            studio.installer_error = driver::elevate(script).is_err();
        }
        let command = studio.installer.as_deref().map(driver::copy_command);
        copy_command(ui, command.as_deref().unwrap_or(driver::COPY_COMMAND));
    });
    if studio.installer_error {
        ui.label(label(
            "Could not open the installer. Try again or copy the command.",
        ));
    } else if studio.installer.is_none() {
        ui.label(label(
            "Run the copied command as administrator from the FeatherCam folder.",
        ));
    }
}

fn step_marker(ui: &mut Ui, state: StepState) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 20.0), egui::Sense::hover());
    let center = egui::pos2(rect.center().x, rect.top() + 10.0);
    let painter = ui.painter();
    match state {
        StepState::Done => {
            painter.circle_filled(center, 8.0, SAGE);
            let check = [
                center + egui::vec2(-3.6, 0.2),
                center + egui::vec2(-1.0, 2.8),
                center + egui::vec2(3.8, -2.6),
            ];
            painter.line_segment([check[0], check[1]], egui::Stroke::new(1.8_f32, WHITE));
            painter.line_segment([check[1], check[2]], egui::Stroke::new(1.8_f32, WHITE));
        }
        StepState::Current => {
            painter.circle_stroke(center, 7.0, egui::Stroke::new(1.5_f32, PRIMARY));
            painter.circle_filled(center, 2.6, PRIMARY);
        }
        StepState::Pending => {
            painter.circle_stroke(center, 7.0, LINE);
        }
    }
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
        "Use the phone as a microphone",
        "Turn on Phone mic in the Microphone section and choose an output under Play through. \
         Windows needs a virtual audio cable for other apps to see it as a microphone. \
         Install VB-CABLE once, choose CABLE Input as the output, then select CABLE Output \
         as the microphone in OBS, Zoom, or Discord.",
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(label("VB-CABLE (free)"));
        ui.hyperlink_to(
            label("vb-audio.com/Cable").color(INK),
            "https://vb-audio.com/Cable/",
        );
    });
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

#[cfg(test)]
mod tests {
    use super::*;
    use feathercam_desktop::{
        protocol::CameraCapability,
        transport::{PhoneCapabilities, Telemetry, UsbDevice},
    };
    use std::path::PathBuf;

    fn phone() -> PhoneCapabilities {
        PhoneCapabilities {
            cameras: vec![CameraCapability {
                id: "0".into(),
                facing: "back".into(),
                label: "Back wide".into(),
                max_zoom: 1.0,
                has_torch: false,
                has_focus_lock: None,
                has_exposure_lock: None,
                exposure_range: None,
                supported_formats: None,
            }],
            active_camera_id: "0".into(),
            width: 1920,
            height: 1080,
            fps: 30,
            bitrate_kbps: 6000,
            output_rotation: None,
            microphone: true,
        }
    }

    fn ready_snapshot() -> Snapshot {
        Snapshot {
            telemetry: Telemetry {
                connection_state: ConnectionState::Connected,
                transport_mode: TransportMode::Usb,
                driver_registered: true,
                adb_available: Some(true),
                ffmpeg_available: Some(true),
                native_decoder_available: Some(true),
                vcam_consumer_connected: true,
                ..Telemetry::default()
            },
            capabilities: Some(phone()),
            usb_devices: vec![UsbDevice {
                serial: "ABC".into(),
                label: "Pixel 8".into(),
                state: "device".into(),
            }],
            adb_path: Some(PathBuf::from(r"C:\Android\platform-tools\adb.exe")),
            ..Snapshot::default()
        }
    }

    fn states(checklist: &Checklist) -> Vec<StepState> {
        checklist.steps.iter().map(|step| step.state).collect()
    }

    #[test]
    fn ready_usb_setup_checks_every_step() {
        let checklist = usb_checklist(&ready_snapshot());
        assert_eq!(checklist.done(), checklist.total());
        assert!(
            checklist
                .steps
                .iter()
                .all(|step| step.state == StepState::Done)
        );
        assert!(checklist.steps[0].detail.contains("adb.exe"));
        assert!(checklist.steps[3].detail.contains("Pixel 8"));
    }

    #[test]
    fn missing_adb_marks_the_first_step_current_and_later_steps_pending() {
        let mut snapshot = ready_snapshot();
        snapshot.telemetry.adb_available = Some(false);
        snapshot.adb_path = None;
        snapshot.usb_devices.clear();
        snapshot.telemetry.connection_state = ConnectionState::Disconnected;
        snapshot.telemetry.vcam_consumer_connected = false;
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.done(), 2);
        assert_eq!(
            states(&checklist),
            [
                StepState::Current,
                StepState::Done,
                StepState::Done,
                StepState::Pending,
                StepState::Pending,
                StepState::Pending,
            ]
        );
        assert_eq!(
            checklist.steps[0].command,
            Some("winget install --id Google.PlatformTools -e")
        );
        assert!(checklist.steps[0].detail.contains("download it for you"));
        // Only the first unfinished step is highlighted; later steps stay pending.
        snapshot.telemetry.driver_registered = false;
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.steps[0].state, StepState::Current);
        assert_eq!(checklist.steps[1].state, StepState::Pending);
        assert_eq!(checklist.steps[2].state, StepState::Done);
    }

    #[test]
    fn unauthorized_phone_shows_android_guidance_and_connect_appears_only_when_ready() {
        let mut snapshot = ready_snapshot();
        snapshot.telemetry.connection_state = ConnectionState::Disconnected;
        snapshot.telemetry.vcam_consumer_connected = false;
        snapshot.usb_devices = vec![UsbDevice {
            serial: "ABC".into(),
            label: "Pixel 8".into(),
            state: "unauthorized".into(),
        }];
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.done(), 3);
        assert_eq!(checklist.steps[3].state, StepState::Current);
        assert!(checklist.steps[3].detail.contains("Allow USB debugging"));
        assert_eq!(checklist.steps[4].state, StepState::Pending);

        snapshot.usb_devices[0].state = "device".into();
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.done(), 4);
        assert_eq!(checklist.steps[3].state, StepState::Done);
        assert_eq!(checklist.steps[4].state, StepState::Current);
        assert!(checklist.steps[4].detail.contains("Start camera"));
        assert_eq!(checklist.steps[5].state, StepState::Pending);
    }

    #[test]
    fn decoder_falls_back_to_ffmpeg_and_missing_both_offers_install() {
        let mut snapshot = ready_snapshot();
        snapshot.telemetry.native_decoder_available = Some(false);
        snapshot.telemetry.ffmpeg_available = Some(true);
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.steps[2].state, StepState::Done);
        assert_eq!(checklist.steps[2].detail, "FFmpeg is ready.");

        snapshot.telemetry.ffmpeg_available = Some(false);
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.steps[2].state, StepState::Current);
        assert_eq!(
            checklist.steps[2].command,
            Some("winget install Gyan.FFmpeg")
        );

        snapshot.telemetry.ffmpeg_available = None;
        let checklist = usb_checklist(&snapshot);
        assert_eq!(checklist.steps[2].state, StepState::Current);
        assert_eq!(checklist.steps[2].command, None);
        assert!(checklist.steps[2].detail.contains("Checking"));
    }
}
