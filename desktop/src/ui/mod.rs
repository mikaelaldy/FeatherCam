mod adb;
mod controls;
mod driver;
mod guide;
mod settings;
mod tray;
mod updates;
mod widgets;

use controls::Controls;
use eframe::egui::{
    self, CentralPanel, Color32, Frame, Margin, Rect, ScrollArea, Sense, SidePanel, Stroke,
    StrokeKind, TextEdit, TextureHandle, TopBottomPanel, Ui, Vec2, ViewportCommand, vec2,
};
use feathercam_desktop::{
    config::{Config, Preset},
    decoder::{DecodedFrame, DecoderBackend},
    protocol::{CameraCapability, ClientControl},
    transport::{
        ConnectionState, ConnectionTarget, PhoneCapabilities, Receiver, Snapshot, Telemetry,
        TransportMode, UsbDevice, manual_address,
    },
    vcam::{UnityCaptureSink, VirtualCameraSink, is_unity_capture_registered},
};
use guide::GuideTab;
use settings::SettingsWriter;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver as InstallReceiver, TryRecvError},
    },
    time::{Duration, Instant},
};
use tray::{Action, Tray};
use widgets::*;

const USB_SETUP_HINT: &str = "Connect with a USB data cable. Turn on USB debugging in your phone's Developer options and tap Allow when prompted. Install ADB on this PC. Wi-Fi needs neither USB debugging nor ADB.";

pub fn window_icon() -> egui::IconData {
    let rgba: &[u8; 64 * 64 * 4] = include_bytes!("../../assets/icon-64.rgba");
    egui::IconData {
        rgba: rgba.to_vec(),
        width: 64,
        height: 64,
    }
}

pub struct Studio {
    receiver: Receiver,
    tray: Option<Tray>,
    updates: updates::Updates,
    show_requested: Arc<AtomicBool>,
    hidden: bool,
    quitting: bool,
    settings: Config,
    settings_writer: SettingsWriter,
    auto_pending: bool,
    restored_session: Option<u64>,
    restore_pending: bool,
    restore_format_after_camera: Option<(String, Instant)>,
    microphone_requested: Option<(u64, bool)>,
    installer: Option<PathBuf>,
    installer_error: bool,
    adb_install: Option<InstallReceiver<Result<PathBuf, String>>>,
    adb_install_error: Option<String>,
    next_driver_check: Instant,
    usb: Option<String>,
    wifi: Option<String>,
    input_error: Option<&'static str>,
    preview: Option<(Arc<DecodedFrame>, TextureHandle)>,
    controls: Controls,
    fullscreen_preview: bool,
    inspector_visible: bool,
    diagnostics_open: bool,
    guide_tab: Option<GuideTab>,
}

impl Studio {
    pub fn new(ctx: &egui::Context, show_requested: Arc<AtomicBool>, hwnd: isize) -> Self {
        let path = Config::path();
        let settings = path.as_deref().map(Config::load).unwrap_or_default();
        widgets::install(ctx);
        let tray = Tray::new(ctx, hwnd)
            .map_err(|error| eprintln!("FeatherCam tray is unavailable: {error}"))
            .ok();
        let hidden = settings.start_minimized && tray.is_some();
        if hidden {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        let (sink, sink_error) = match UnityCaptureSink::new(0) {
            Ok(sink) => (Some(Box::new(sink) as Box<dyn VirtualCameraSink>), None),
            Err(error) => (
                None,
                Some(format!("Could not open the virtual webcam. {error}")),
            ),
        };
        let registered = is_unity_capture_registered();
        let receiver = Receiver::start(sink, registered);
        receiver.set_transform(settings.transform());
        receiver.set_portrait_passthrough(settings.portrait_passthrough);
        receiver.set_auto_orientation(settings.auto_orientation);
        receiver.set_audio_output(settings.audio_output.clone());
        if let Some(error) = sink_error {
            receiver.report_webcam_error(error);
        }
        let mut updates = updates::Updates::default();
        updates.check_silently(ctx);
        Self {
            receiver,
            tray,
            updates,
            show_requested,
            hidden,
            quitting: false,
            usb: settings.last_usb_serial.clone(),
            settings,
            settings_writer: SettingsWriter::new(path),
            auto_pending: true,
            restored_session: None,
            restore_pending: false,
            restore_format_after_camera: None,
            microphone_requested: None,
            installer: if registered {
                None
            } else {
                driver::find_installer()
            },
            installer_error: false,
            adb_install: None,
            adb_install_error: None,
            next_driver_check: Instant::now() + Duration::from_secs(2),
            wifi: None,
            input_error: None,
            preview: None,
            controls: Controls::default(),
            fullscreen_preview: false,
            inspector_visible: true,
            diagnostics_open: false,
            guide_tab: None,
        }
    }

    fn update_window(&mut self, ctx: &egui::Context, snapshot: &Snapshot) -> bool {
        let mut shown = self.show_requested.swap(false, Ordering::Relaxed);
        if let Some(tray) = &self.tray {
            let next_lens = snapshot.capabilities.as_ref().and_then(alternate_lens);
            tray.set_controls(next_lens.is_some(), snapshot.capabilities.is_some());
            while let Some(action) = tray.action() {
                match action {
                    Action::Show => shown = true,
                    Action::SwitchLens => {
                        if let Some(camera) = next_lens {
                            self.settings.preferred_camera_id = Some(camera.id.clone());
                            self.receiver.send_control(ClientControl::SetCamera {
                                camera_id: camera.id.clone(),
                            });
                        }
                    }
                    Action::Blackout if snapshot.capabilities.is_some() => {
                        self.controls.toggle_blackout(&self.receiver)
                    }
                    Action::Blackout => {}
                    Action::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
        }
        if self.quitting {
            return false;
        }
        if shown {
            self.hidden = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if self.tray.is_none() {
            return true;
        }
        let close = ctx.input(|input| input.viewport().close_requested());
        let keep_session = snapshot.telemetry.connection_state != ConnectionState::Disconnected;
        if close && (keep_session || self.settings.start_minimized) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if !shown && !self.hidden {
                self.hidden = true;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }
        !self.hidden
    }

    fn connect(&mut self, snapshot: &Snapshot) {
        self.input_error = None;
        let target = match self.settings.transport_mode {
            TransportMode::Usb => self.usb.clone().map(ConnectionTarget::Usb),
            TransportMode::Wifi if !self.settings.manual_ip.trim().is_empty() => {
                let Some(address) = manual_address(&self.settings.manual_ip) else {
                    self.input_error = Some("Enter an IP address or an IP address and port.");
                    return;
                };
                Some(ConnectionTarget::Manual(address))
            }
            TransportMode::Wifi => self.wifi.clone().map(ConnectionTarget::Discovered),
        };
        if let Some(ConnectionTarget::Usb(serial)) = &target
            && let Some(device) = snapshot
                .usb_devices
                .iter()
                .find(|device| &device.serial == serial)
            && !device.is_ready()
        {
            self.input_error = Some(device.guidance());
        } else if let Some(target) = target {
            self.connect_to(target);
        } else if self.settings.transport_mode == TransportMode::Usb {
            self.input_error = Some(if snapshot.telemetry.adb_available == Some(false) {
                "Install ADB or switch to Wi-Fi."
            } else {
                "Plug in the phone and allow USB debugging."
            });
        } else {
            self.input_error = Some("Choose a phone or enter its IP address.");
        }
    }

    fn connect_to(&mut self, target: ConnectionTarget) {
        self.auto_pending = false;
        self.restore_pending = true;
        self.restore_format_after_camera = None;
        self.input_error = None;
        if let ConnectionTarget::Usb(serial) = &target {
            self.settings.last_usb_serial = Some(serial.clone());
        }
        self.controls.reset_phone();
        self.receiver.connect(target);
    }

    fn update_targets(&mut self, snapshot: &Snapshot) {
        if snapshot.telemetry.connection_state != ConnectionState::Disconnected {
            return;
        }
        let ready_usb = |serial: &str| {
            snapshot
                .usb_devices
                .iter()
                .any(|device| device.serial == serial && device.is_ready())
        };
        if !self.usb.as_deref().is_some_and(ready_usb) {
            self.usb = self
                .settings
                .last_usb_serial
                .as_deref()
                .filter(|serial| ready_usb(serial))
                .map(str::to_owned)
                .or_else(|| {
                    snapshot
                        .usb_devices
                        .iter()
                        .find(|device| device.is_ready())
                        .map(|device| device.serial.clone())
                })
                .or_else(|| {
                    snapshot
                        .usb_devices
                        .iter()
                        .find(|device| {
                            Some(&device.serial) == self.settings.last_usb_serial.as_ref()
                        })
                        .or_else(|| snapshot.usb_devices.first())
                        .map(|device| device.serial.clone())
                });
        }
        if !snapshot
            .wifi_devices
            .iter()
            .any(|device| Some(&device.id) == self.wifi.as_ref())
        {
            self.wifi = snapshot
                .wifi_devices
                .first()
                .map(|device| device.id.clone());
        }
        if !self.auto_pending || !self.settings.auto_connect {
            return;
        }
        let target = match self.settings.transport_mode {
            TransportMode::Usb => self
                .usb
                .clone()
                .filter(|serial| ready_usb(serial))
                .map(ConnectionTarget::Usb),
            TransportMode::Wifi => manual_address(&self.settings.manual_ip)
                .map(ConnectionTarget::Manual)
                .or_else(|| self.wifi.clone().map(ConnectionTarget::Discovered)),
        };
        if let Some(target) = target {
            self.connect_to(target);
        }
    }

    fn restore_phone_settings(&mut self, snapshot: &Snapshot) {
        let Some(info) = &snapshot.capabilities else {
            return;
        };
        if self.restored_session != Some(snapshot.session_id) {
            self.controls.reset_phone();
            self.restored_session = Some(snapshot.session_id);
            self.restore_format_after_camera = None;
            if !std::mem::take(&mut self.restore_pending) {
                return;
            }
            if let Some(camera_id) = &self.settings.preferred_camera_id
                && info.active_camera_id != *camera_id
                && info.cameras.iter().any(|camera| camera.id == *camera_id)
            {
                self.receiver.send_control(ClientControl::SetCamera {
                    camera_id: camera_id.clone(),
                });
                // The phone applies one camera or encoder reconfiguration at a time.
                self.restore_format_after_camera =
                    Some((camera_id.clone(), Instant::now() + Duration::from_secs(3)));
            }
        } else if self.restore_format_after_camera.is_none() {
            return;
        }

        if let Some((camera_id, deadline)) = &self.restore_format_after_camera
            && info.active_camera_id != *camera_id
        {
            if Instant::now() >= *deadline {
                self.restore_format_after_camera = None;
            }
            return;
        }
        self.restore_format_after_camera = None;
        if let Some(command) = saved_format(&self.settings, info) {
            self.receiver.send_control(command);
        }
    }

    fn sync_microphone(&mut self, snapshot: &Snapshot) {
        let Some(info) = &snapshot.capabilities else {
            self.microphone_requested = None;
            return;
        };
        if snapshot.telemetry.connection_state != ConnectionState::Connected {
            return;
        }
        let supported = info.microphone;
        let want = self.settings.phone_microphone && supported;
        if self.microphone_requested == Some((snapshot.session_id, want)) {
            return;
        }
        self.microphone_requested = Some((snapshot.session_id, want));
        if supported {
            self.receiver
                .send_control(ClientControl::SetMicrophone { enabled: want });
        }
    }

    pub(super) fn adb_installing(&self) -> bool {
        self.adb_install.is_some()
    }

    pub(super) fn start_adb_install(&mut self) {
        if self.adb_install.is_some() {
            return;
        }
        self.adb_install_error = None;
        let (send, receive) = mpsc::channel();
        self.adb_install = Some(receive);
        let _ = std::thread::Builder::new()
            .name("feathercam-adb-install".into())
            .spawn(move || {
                let _ = send.send(adb::install());
            });
    }

    fn poll_adb_install(&mut self) {
        let result = match &self.adb_install {
            Some(pending) => match pending.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err("The ADB download stopped unexpectedly.".into()))
                }
            },
            None => None,
        };
        if let Some(result) = result {
            self.adb_install = None;
            match result {
                Ok(_) => {
                    self.adb_install_error = None;
                    self.receiver.refresh_usb();
                }
                Err(error) => self.adb_install_error = Some(error),
            }
        }
    }

    fn setup_progress(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        if self.settings.transport_mode == TransportMode::Usb
            && guide::show_usb_progress(ui, snapshot)
        {
            self.guide_tab = Some(GuideTab::Usb);
        }
    }

    fn header(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        let can_disconnect = snapshot.telemetry.connection_state != ConnectionState::Disconnected;
        let transport = if can_disconnect {
            snapshot.telemetry.transport_mode
        } else {
            self.settings.transport_mode
        };
        TopBottomPanel::top("connection")
            .exact_height(52.0)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let header_width = ui.available_width();
                    right(ui, |ui| {
                        let action = if can_disconnect {
                            ("Disconnect", ButtonStyle::Danger)
                        } else {
                            ("Connect", ButtonStyle::Primary)
                        };
                        if button(ui, action.0, action.1).clicked() {
                            if can_disconnect {
                                self.auto_pending = false;
                                self.receiver.disconnect();
                            } else {
                                self.connect(snapshot);
                            }
                        }
                        ui.add_enabled_ui(!can_disconnect, |ui| {
                            ui.set_opacity(1.0);
                            track(ui, |ui| {
                                // The header actions are laid out from right to left.
                                for (mode, name) in
                                    [(TransportMode::Wifi, "Wi-Fi"), (TransportMode::Usb, "USB")]
                                {
                                    if button(ui, name, ButtonStyle::Segment(transport == mode))
                                        .clicked()
                                    {
                                        self.settings.transport_mode = mode;
                                        self.input_error = None;
                                    }
                                }
                            });
                        });
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            self.header_left(ui, &snapshot.telemetry, transport, header_width);
                        });
                    });
                });
                hairline(ui, ui.min_rect().expand2(vec2(12.0, 8.0)), true);
            });
    }

    fn header_left(
        &mut self,
        ui: &mut Ui,
        telemetry: &Telemetry,
        transport: TransportMode,
        header_width: f32,
    ) {
        let ctx = ui.ctx().clone();
        let normal_spacing = ui.spacing().item_spacing.x;
        let normal_padding = ui.spacing().button_padding.x;
        ui.spacing_mut().button_padding.x = 0.0;
        if header_width < 440.0 {
            ui.spacing_mut().item_spacing.x = 4.0;
        }
        ui.menu_button(title("FeatherCam"), |ui| {
            ui.spacing_mut().button_padding.x = normal_padding;
            ui.spacing_mut().item_spacing.x = normal_spacing;
            if ui.button("Setup guide").clicked() {
                self.guide_tab = Some(transport.into());
                ui.close();
            }
            if ui.button("Diagnostics").clicked() {
                self.diagnostics_open = true;
                ui.close();
            }
            let update = self.updates.available_tag();
            let action = update.map_or_else(
                || "Check for updates".into(),
                |tag| format!("Update available ({tag})"),
            );
            if ui.button(action).clicked() {
                if update.is_some() {
                    self.updates.open(&ctx);
                } else {
                    self.updates.check(&ctx);
                }
                ui.close();
            }
            if ui.button("Quit FeatherCam").clicked() {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
                ui.close();
            }
        });
        ui.spacing_mut().button_padding.x = normal_padding;
        ui.spacing_mut().item_spacing.x = normal_spacing;
        if let Some(tag) = self.updates.available_tag() {
            let versioned = format!("Update {tag}");
            let text_width = ui
                .painter()
                .layout_no_wrap(versioned.clone(), egui::FontId::proportional(12.5), WHITE)
                .size()
                .x;
            let caption = if ui.available_width() >= text_width + 16.0 {
                versioned.as_str()
            } else {
                "Update"
            };
            if button(ui, caption, ButtonStyle::Pill(true))
                .on_hover_text(format!("FeatherCam {tag} is available"))
                .clicked()
            {
                self.updates.open(&ctx);
            }
        } else if header_width >= 520.0
            && !self.updates.is_checking()
            && button(
                ui,
                concat!("v", env!("CARGO_PKG_VERSION")),
                ButtonStyle::SegmentAction,
            )
            .on_hover_text("FeatherCam updates")
            .clicked()
        {
            self.updates.open(&ctx);
        }
        if ui.available_width() >= 7.0 {
            dot(ui, signal(telemetry));
            if ui.available_width() >= 100.0 {
                ui.label(label(connection_label(telemetry.connection_state)));
            }
        }
    }

    fn devices(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        let editable = snapshot.telemetry.connection_state == ConnectionState::Disconnected;
        match self.settings.transport_mode {
            TransportMode::Usb => {
                ui.horizontal(|ui| {
                    let devices = &snapshot.usb_devices;
                    let current = devices
                        .iter()
                        .find(|device| Some(&device.serial) == self.usb.as_ref())
                        .map_or_else(|| "No USB phone".to_owned(), usb_label);
                    ui.add_enabled_ui(editable && !devices.is_empty(), |ui| {
                        let response = combo(
                            ui,
                            "usb-device",
                            &current,
                            (ui.available_width() - 128.0).min(300.0),
                            |ui| {
                                for device in devices {
                                    let name = usb_label(device);
                                    ui.add_enabled_ui(device.is_ready(), |ui| {
                                        if ui
                                            .selectable_label(
                                                Some(&device.serial) == self.usb.as_ref(),
                                                body(name),
                                            )
                                            .on_hover_text(&device.serial)
                                            .clicked()
                                        {
                                            self.usb = Some(device.serial.clone());
                                            self.settings.last_usb_serial = self.usb.clone();
                                            self.input_error = None;
                                        }
                                    });
                                }
                            },
                        );
                        if devices.is_empty() {
                            response.on_disabled_hover_text(USB_SETUP_HINT);
                        }
                    });
                    if button(ui, "Refresh", ButtonStyle::Secondary)
                        .on_hover_text("Scan again for USB phones")
                        .clicked()
                    {
                        self.receiver.refresh_usb();
                    }
                });
            }
            TransportMode::Wifi => {
                ui.add_enabled_ui(editable, |ui| {
                    ui.horizontal(|ui| {
                        let devices = &snapshot.wifi_devices;
                        let selected = devices
                            .iter()
                            .find(|device| Some(&device.id) == self.wifi.as_ref());
                        let current = selected.map_or("Nearby phones", |device| &device.label);
                        let width = (ui.available_width() * 0.44).max(125.0);
                        ui.add_enabled_ui(!devices.is_empty(), |ui| {
                            combo(ui, "wifi-device", current, width, |ui| {
                                for device in devices {
                                    if ui
                                        .selectable_label(
                                            Some(&device.id) == self.wifi.as_ref(),
                                            body(&device.label),
                                        )
                                        .clicked()
                                    {
                                        self.wifi = Some(device.id.clone());
                                        self.settings.manual_ip.clear();
                                        self.input_error = None;
                                    }
                                }
                            });
                        });
                        let input = ui.add(
                            TextEdit::singleline(&mut self.settings.manual_ip)
                                .hint_text(label("IP address or IP:port"))
                                .font(egui::TextStyle::Body)
                                .margin(Margin::symmetric(10, 7))
                                .desired_width((ui.available_width() - 22.0).max(85.0)),
                        );
                        focus(ui, &input, 6, HOVER);
                        if input.changed() {
                            self.auto_pending = false;
                            self.input_error = None;
                        }
                        if input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            self.connect(snapshot);
                        }
                    });
                });
            }
        }
        if let Some(message) = self.input_error {
            ui.label(label(message).color(INK));
        }
    }

    fn guidance(&mut self, ui: &mut Ui, telemetry: &Telemetry) {
        let missing_driver = !telemetry.driver_registered;
        let missing_decoder = telemetry.ffmpeg_available == Some(false)
            && telemetry.native_decoder_available == Some(false);
        let missing_adb = telemetry.adb_available == Some(false);
        if !missing_driver && !missing_decoder && !missing_adb {
            return;
        }
        Frame::new()
            .fill(SURFACE)
            .stroke(Stroke::new(1.0_f32, DANGER))
            .corner_radius(6)
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if missing_driver {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(label("Virtual webcam driver missing.").color(INK));
                        if let Some(script) = &self.installer
                            && button(ui, "Install driver", ButtonStyle::Primary).clicked()
                        {
                            self.installer_error = driver::elevate(script).is_err();
                        }
                        let command = self.installer.as_deref().map(driver::copy_command);
                        copy_command(ui, command.as_deref().unwrap_or(driver::COPY_COMMAND));
                    });
                    if self.installer_error {
                        ui.label(label(
                            "Could not open the installer. Try again or copy the command.",
                        ));
                    } else if self.installer.is_none() {
                        ui.label(label(
                            "Run the copied command as administrator from the FeatherCam folder.",
                        ));
                    }
                }
                if missing_decoder {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(label("Install FFmpeg to decode the phone video.").color(INK));
                        copy_command(ui, "scoop install ffmpeg");
                    });
                }
                if missing_adb {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(label("USB needs ADB. Wi-Fi works without it.").color(INK))
                            .on_hover_text(
                                r"Install Android Platform Tools (adb). FeatherCam checks PATH, platform-tools under ANDROID_HOME or ANDROID_SDK_ROOT, %LOCALAPPDATA%\Android\Sdk\platform-tools, %LOCALAPPDATA%\FeatherCam\platform-tools, and Scoop's adb and android-clt folders. It uses adb forward to route a local Windows port to port 47470 on the phone.",
                            );
                        if self.adb_installing() {
                            ui.label(label("Downloading ADB..."));
                        } else if button(ui, "Install ADB", ButtonStyle::Primary).clicked() {
                            self.start_adb_install();
                        }
                        copy_command(ui, "winget install --id Google.PlatformTools -e");
                    });
                    if let Some(error) = &self.adb_install_error {
                        ui.add(egui::Label::new(label(error.as_str()).color(INK)).wrap());
                    }
                }
            });
        ui.add_space(6.0);
    }

    fn viewfinder(&mut self, ui: &mut Ui, snapshot: &Snapshot, size: Vec2) {
        let (stage, _) = ui.allocate_exact_size(size, Sense::hover());
        if !ui.is_rect_visible(stage) {
            return;
        }
        ui.painter().rect_filled(stage, 10, BG);
        let outline = if let Some(frame) = &snapshot.preview {
            if self
                .preview
                .as_ref()
                .is_none_or(|(prior, _)| !Arc::ptr_eq(prior, frame))
            {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [frame.width as usize, frame.height as usize],
                    &frame.rgba,
                );
                let texture = match self.preview.take() {
                    Some((_, mut texture)) => {
                        texture.set(image, egui::TextureOptions::LINEAR);
                        texture
                    }
                    None => {
                        ui.ctx()
                            .load_texture("Phone video", image, egui::TextureOptions::LINEAR)
                    }
                };
                self.preview = Some((Arc::clone(frame), texture));
            }
            self.preview.as_ref().map_or(stage, |(frame, texture)| {
                let bounds = stage.shrink(1.0);
                let source = vec2(frame.width as f32, frame.height as f32);
                let scale = (bounds.width() / source.x).min(bounds.height() / source.y);
                if self.settings.preview_fill {
                    let fill = (bounds.width() / source.x).max(bounds.height() / source.y);
                    let visible = bounds.size() / (source * fill);
                    let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), visible);
                    ui.painter().image(texture.id(), bounds, uv, Color32::WHITE);
                    return stage;
                }
                let rect = Rect::from_center_size(bounds.center(), source * scale);
                let radius = 9.0_f32.min(rect.width().min(rect.height()) * 0.5);
                rounded_image(ui, texture.id(), rect, radius);
                rect.expand(1.0)
            })
        } else {
            self.preview = None;
            let (message, hint) = match snapshot.telemetry.connection_state {
                ConnectionState::Reconnecting => {
                    ("Reconnecting...", "Keep FeatherCam open on your phone.")
                }
                ConnectionState::Connecting => {
                    ("Waiting for phone", "Keep FeatherCam open on your phone.")
                }
                ConnectionState::Connected => (
                    "Waiting for video",
                    "Check that the phone camera is running.",
                ),
                ConnectionState::Disconnected
                    if self.settings.transport_mode == TransportMode::Wifi =>
                {
                    (
                        "Waiting for phone",
                        "Choose a phone or enter its IP address.",
                    )
                }
                ConnectionState::Disconnected => ("Waiting for phone", USB_SETUP_HINT),
            };
            let error = self.connection_issue(snapshot);
            let hint = error.unwrap_or(hint);
            let show_guide = snapshot.telemetry.connection_state == ConnectionState::Disconnected;
            let font = egui::TextStyle::Small.resolve(ui.style());
            let hint_height = ui
                .painter()
                .layout(
                    hint.to_owned(),
                    font,
                    MUTED,
                    (stage.width() - 32.0).max(1.0),
                )
                .size()
                .y;
            let bounds = Rect::from_center_size(
                stage.center(),
                vec2(
                    (stage.width() - 24.0).max(1.0),
                    28.0 + hint_height + if show_guide { 32.0 } else { 0.0 },
                ),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(stage.shrink(1.0)));
                ui.vertical_centered(|ui| {
                    ui.label(body(message));
                    ui.add(
                        egui::Label::new(label(hint))
                            .wrap()
                            .halign(egui::Align::Center),
                    );
                    if show_guide && button(ui, "Setup guide", ButtonStyle::SegmentAction).clicked()
                    {
                        self.guide_tab = Some(self.settings.transport_mode.into());
                    }
                });
            });
            stage
        };
        ui.painter()
            .rect_stroke(outline, 10, LINE, StrokeKind::Inside);
    }

    fn footer(ctx: &egui::Context, telemetry: &Telemetry, selected: TransportMode) {
        TopBottomPanel::bottom("telemetry")
            .exact_height(32.0)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ctx, |ui| {
                hairline(ui, ui.max_rect().expand2(vec2(8.0, 0.0)), false);
                let compact = ui.available_width() < 470.0;
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    dot(ui, signal(telemetry));
                    let mode = if telemetry.connection_state == ConnectionState::Disconnected {
                        selected
                    } else {
                        telemetry.transport_mode
                    };
                    ui.label(
                        label(if mode == TransportMode::Usb {
                            "USB"
                        } else {
                            "Wi-Fi"
                        })
                        .color(INK),
                    )
                    .on_hover_text(connection_label(telemetry.connection_state));
                    match telemetry.decoder_backend {
                        Some(DecoderBackend::MediaFoundation) => {
                            ui.label(label("MF Native"));
                        }
                        Some(DecoderBackend::D3d11va) => {
                            if !compact {
                                dot(ui, SAGE);
                            }
                            ui.label(label("D3D11VA"));
                        }
                        Some(DecoderBackend::Cpu) => {
                            ui.label(label("CPU"));
                        }
                        None => {}
                    }
                    ui.label(label(if compact {
                        match telemetry.connection_state {
                            ConnectionState::Connected => "Connected",
                            ConnectionState::Connecting => "Connecting",
                            ConnectionState::Reconnecting => "Reconnecting",
                            ConnectionState::Disconnected => "Disconnected",
                        }
                    } else if telemetry.vcam_consumer_connected {
                        "Webcam active"
                    } else {
                        "Standby"
                    }));
                    right(ui, |ui| {
                        let fps = if telemetry.actual_fps > 0.0 {
                            format!("{:.0}", telemetry.actual_fps)
                        } else {
                            "—".into()
                        };
                        let bitrate = if telemetry.bitrate_mbps > 0.0 {
                            format!("{:.1}", telemetry.bitrate_mbps)
                        } else {
                            "—".into()
                        };
                        let dropped = if compact {
                            String::new()
                        } else {
                            format!(" · {} dropped", telemetry.dropped_frames)
                        };
                        let metrics = format!(
                            "{fps} fps · {} ms · {bitrate} Mbps · {}%{dropped}",
                            telemetry.latency_ms.map_or("—".into(), |ms| ms.to_string()),
                            telemetry
                                .battery_pct
                                .map_or("—".into(), |percent| percent.to_string()),
                        );
                        ui.label(tabular(ui, &metrics, INK)).on_hover_text(
                            "Estimated video latency, phone battery, and receiver queue drops",
                        );
                    });
                });
            });
    }
    fn connection_issue<'a>(&self, snapshot: &'a Snapshot) -> Option<&'a str> {
        if snapshot.telemetry.connection_state != ConnectionState::Disconnected {
            return snapshot.connection_error.as_deref();
        }
        let discovery_error = match self.settings.transport_mode {
            TransportMode::Usb => snapshot.usb_error.as_deref(),
            TransportMode::Wifi => snapshot.wifi_error.as_deref(),
        };
        self.input_error.or(discovery_error).or_else(|| {
            (self.settings.transport_mode == TransportMode::Usb)
                .then(|| {
                    snapshot.usb_devices.iter().find(|device| {
                        Some(&device.serial) == self.usb.as_ref() && !device.is_ready()
                    })
                })
                .flatten()
                .map(UsbDevice::guidance)
        })
    }

    fn show_diagnostics(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        if !self.diagnostics_open {
            return;
        }
        let telemetry = &snapshot.telemetry;
        let path = snapshot
            .adb_path
            .as_ref()
            .map_or_else(|| "Checking…".into(), |path| path.display().to_string());
        let mut report = format!(
            "FeatherCam {}\nConnection  {} · {:?}\nADB  {}\nDecoder  {}\n",
            env!("CARGO_PKG_VERSION"),
            connection_label(telemetry.connection_state),
            telemetry.transport_mode,
            path,
            telemetry.decoder_backend.map_or_else(
                || "Waiting for video".into(),
                |backend| format!("{backend:?}")
            ),
        );
        for device in &snapshot.usb_devices {
            report.push_str(&format!(
                "  {} ({}) · {}\n",
                device.label, device.serial, device.state
            ));
        }
        if snapshot.usb_devices.is_empty() {
            report.push_str("  No devices detected\n");
        }
        if let Some(error) = &snapshot.usb_error {
            report.push_str(&format!("ADB error  {error}\n"));
        }
        if let Some(error) = &telemetry.last_error {
            report.push_str(&format!("Current error  {error}\n"));
        }
        report.push('\n');
        report.push_str(&feathercam_desktop::diagnostics::report());
        let modal = egui::Modal::new(egui::Id::new("diagnostics")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 64.0).clamp(260.0, 620.0));
            ui.heading("Diagnostics");
            ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() - 180.0).clamp(160.0, 450.0))
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut report.as_str())
                            .desired_width(f32::INFINITY)
                            .font(egui::TextStyle::Monospace),
                    );
                });
            ui.horizontal(|ui| {
                if button(ui, "Copy diagnostics", ButtonStyle::Secondary)
                    .on_hover_text("Copy the connection and camera report to the clipboard")
                    .clicked()
                {
                    ctx.copy_text(report);
                }
                if button(ui, "Close", ButtonStyle::Secondary).clicked() {
                    ui.close();
                }
            });
        });
        if modal.should_close() {
            self.diagnostics_open = false;
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen_preview = !self.fullscreen_preview;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen_preview));
    }

    fn preview_toolbar(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        ui.horizontal(|ui| {
            track(ui, |ui| {
                for (fill, name) in [(false, "Fit"), (true, "Fill")] {
                    if button(
                        ui,
                        name,
                        ButtonStyle::Segment(self.settings.preview_fill == fill),
                    )
                    .on_hover_text("Preview framing only")
                    .clicked()
                    {
                        self.settings.preview_fill = fill;
                    }
                }
                let name = if self.fullscreen_preview {
                    "Exit fullscreen"
                } else {
                    "Fullscreen"
                };
                if button(ui, name, ButtonStyle::SegmentAction)
                    .on_hover_text("F11. Press Escape to exit fullscreen.")
                    .clicked()
                {
                    self.toggle_fullscreen(ui.ctx());
                }
                if !self.fullscreen_preview
                    && button(ui, "Controls", ButtonStyle::Segment(self.inspector_visible))
                        .on_hover_text("Show or hide the camera inspector")
                        .clicked()
                {
                    self.inspector_visible = !self.inspector_visible;
                }
                if let Some(frame) = &snapshot.preview {
                    ui.add_space(8.0);
                    let padded = frame.width < frame.height && !self.settings.portrait_passthrough;
                    let resolution = format!("{} × {}", frame.width, frame.height);
                    let help = if padded {
                        format!(
                            "Preview resolution. Webcam canvas is {} × {} with side bars.",
                            frame.height, frame.width
                        )
                    } else {
                        "Preview and webcam source resolution".into()
                    };
                    ui.label(label(resolution)).on_hover_text(help);
                }
            });
        });
        if snapshot.preview.is_some()
            && let Some(error) = self.connection_issue(snapshot)
        {
            ui.label(label(error));
        }
        ui.add_space(4.0);
    }

    fn render(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        self.updates.poll();
        let modal_open =
            self.guide_tab.is_some() || self.updates.is_open() || self.diagnostics_open;
        if !modal_open
            && ctx.input(|input| {
                input.key_pressed(egui::Key::F11)
                    || (self.fullscreen_preview && input.key_pressed(egui::Key::Escape))
            })
        {
            self.toggle_fullscreen(ctx);
        }
        self.render_studio(ctx, snapshot);
        self.updates.show(ctx);
        self.show_diagnostics(ctx, snapshot);
        guide::show_guide(ctx, self, snapshot);
    }

    fn render_studio(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        if self.fullscreen_preview {
            CentralPanel::default()
                .frame(Frame::new().fill(BG))
                .show(ctx, |ui| {
                    self.preview_toolbar(ui, snapshot);
                    self.viewfinder(ui, snapshot, ui.available_size());
                });
            return;
        }
        self.header(ctx, snapshot);
        Self::footer(ctx, &snapshot.telemetry, self.settings.transport_mode);
        if ctx.screen_rect().width() >= 820.0 {
            if self.inspector_visible {
                SidePanel::right("inspector")
                    .resizable(false)
                    .exact_width(360.0)
                    .frame(Frame::new().fill(SURFACE).inner_margin(14))
                    .show(ctx, |ui| {
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                self.devices(ui, snapshot);
                                self.setup_progress(ui, snapshot);
                                self.guidance(ui, &snapshot.telemetry);
                                if let Some(error) = snapshot.telemetry.last_error.as_deref()
                                    && snapshot.connection_error.is_none()
                                {
                                    ui.label(label(error));
                                }
                                divider(ui);
                                self.controls.show(
                                    ui,
                                    &self.receiver,
                                    snapshot,
                                    &mut self.settings,
                                );
                            });
                    });
            }
            CentralPanel::default()
                .frame(Frame::new().fill(BG).inner_margin(16))
                .show(ctx, |ui| {
                    self.preview_toolbar(ui, snapshot);
                    self.viewfinder(ui, snapshot, ui.available_size());
                });
            return;
        }

        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(12))
            .show(ctx, |ui| {
                let height_limit = (ui.available_height() * 0.44).max(200.0);
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.devices(ui, snapshot);
                        let width = ui.available_width();
                        let ratio = snapshot
                            .preview
                            .as_ref()
                            .map_or(9.0 / 16.0, |frame| frame.height as f32 / frame.width as f32);
                        let height = (width * ratio).min(height_limit);
                        self.preview_toolbar(ui, snapshot);
                        self.viewfinder(ui, snapshot, vec2(width, height));
                        self.guidance(ui, &snapshot.telemetry);
                        if let Some(error) = snapshot.telemetry.last_error.as_deref()
                            && snapshot.connection_error.is_none()
                        {
                            ui.label(label(error));
                        }
                        if self.inspector_visible {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(SURFACE)
                                .corner_radius(10)
                                .inner_margin(14)
                                .show(ui, |ui| {
                                    self.controls.show(
                                        ui,
                                        &self.receiver,
                                        snapshot,
                                        &mut self.settings,
                                    );
                                });
                        }
                    });
            });
    }
}

impl eframe::App for Studio {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let previous = self.settings.clone();
        let mut snapshot = self.receiver.snapshot();
        if !snapshot.telemetry.driver_registered && Instant::now() >= self.next_driver_check {
            self.next_driver_check = Instant::now() + Duration::from_secs(2);
            let registered = is_unity_capture_registered();
            self.receiver.set_driver_registered(registered);
            snapshot.telemetry.driver_registered = registered;
        }
        self.poll_adb_install();
        if self.adb_install.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        self.restore_phone_settings(&snapshot);
        self.sync_microphone(&snapshot);
        self.controls
            .synchronize_phone(snapshot.capabilities.as_ref());
        let visible = self.update_window(ctx, &snapshot);
        if !self.quitting {
            self.update_targets(&snapshot);
        }
        let minimized = ctx.input(|input| input.viewport().minimized == Some(true));
        if visible && !minimized {
            self.render(ctx, &snapshot);
        } else {
            self.preview = None;
        }
        if self.settings != previous {
            self.receiver
                .set_portrait_passthrough(self.settings.portrait_passthrough);
            self.receiver
                .set_auto_orientation(self.settings.auto_orientation);
            if self.settings.audio_output != previous.audio_output {
                self.receiver
                    .set_audio_output(self.settings.audio_output.clone());
            }
            self.settings_writer.save(&self.settings);
        }
        if !visible || minimized {
            if !self.quitting {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            return;
        }
        ctx.request_repaint_after(if snapshot.preview.is_some() {
            let fps = snapshot.capabilities.as_ref().map_or(30, |phone| phone.fps);
            Duration::from_millis(1000 / u64::from(fps.clamp(20, 60)))
        } else if snapshot.telemetry.connection_state == ConnectionState::Disconnected {
            Duration::from_millis(250)
        } else {
            Duration::from_millis(100)
        });
    }
}

fn copy_command(ui: &mut Ui, command: &str) {
    let id = ui.make_persistent_id(command);
    let now = ui.input(|input| input.time);
    let copied = ui
        .data(|data| data.get_temp::<f64>(id))
        .is_some_and(|until| until > now);
    if button(
        ui,
        if copied { "Copied" } else { "Copy command" },
        ButtonStyle::Secondary,
    )
    .on_hover_text(command)
    .clicked()
    {
        ui.ctx().copy_text(command.into());
        ui.data_mut(|data| data.insert_temp(id, now + 1.5));
    }
}

fn alternate_lens(info: &PhoneCapabilities) -> Option<&CameraCapability> {
    let current = info
        .cameras
        .iter()
        .find(|camera| camera.id == info.active_camera_id)?;
    let next = if current.facing == "front" {
        "back"
    } else {
        "front"
    };
    info.cameras.iter().find(|camera| camera.facing == next)
}

fn connection_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connected => "Phone connected",
        ConnectionState::Connecting => "Connecting to phone",
        ConnectionState::Reconnecting => "Reconnecting to phone",
        ConnectionState::Disconnected => "Phone disconnected",
    }
}

fn usb_label(device: &UsbDevice) -> String {
    match device.state.as_str() {
        "device" => device.label.clone(),
        "unauthorized" => format!("{} · Allow USB debugging", device.label),
        state => format!("{} · {state}", device.label),
    }
}

fn saved_format(settings: &Config, info: &PhoneCapabilities) -> Option<ClientControl> {
    let portrait = info.width < info.height;
    let (width, height, fps) = settings.source_format(portrait);
    let mode_changed = (width, height, fps) != (info.width, info.height, info.fps);
    if mode_changed {
        // A phone may fall back at startup even when Camera2 advertises the default mode.
        let default = Preset::default();
        if settings.preset == default && settings.bitrate_kbps == default.default_bitrate() {
            return None;
        }
        let formats = info
            .cameras
            .iter()
            .find(|camera| camera.id == info.active_camera_id)?
            .supported_formats
            .as_ref()?;
        if !formats.contains(&[width, height, fps]) {
            return None;
        }
    } else if settings.bitrate_kbps == info.bitrate_kbps {
        return None;
    }
    Some(settings.format_command(portrait))
}

fn signal(telemetry: &Telemetry) -> Color32 {
    if telemetry.last_error.is_some() {
        DANGER
    } else if telemetry.connection_state == ConnectionState::Connected {
        SAGE
    } else {
        MUTED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_format_respects_phone_support_and_startup_fallback() {
        let settings = Config::default();
        let mut phone = PhoneCapabilities {
            cameras: vec![CameraCapability {
                id: "0".into(),
                facing: "back".into(),
                label: "Back wide".into(),
                max_zoom: 1.0,
                has_torch: false,
                has_focus_lock: None,
                has_exposure_lock: None,
                exposure_range: None,
                supported_formats: Some(vec![[1920, 1080, 30], [1280, 720, 60]]),
            }],
            active_camera_id: "0".into(),
            width: 1280,
            height: 720,
            fps: 30,
            bitrate_kbps: 3500,
            output_rotation: None,
            microphone: true,
        };
        assert_eq!(saved_format(&settings, &phone), None);
        let settings = Config {
            preset: Preset::P720p60,
            bitrate_kbps: 5000,
            ..settings
        };
        assert_eq!(
            saved_format(&settings, &phone),
            Some(settings.format_command(false))
        );
        phone.cameras[0].supported_formats = None;
        assert_eq!(saved_format(&settings, &phone), None);
    }

    fn studio_fixture() -> (Studio, Snapshot) {
        let app = Studio {
            receiver: Receiver::start(None, true),
            tray: None,
            updates: Default::default(),
            show_requested: Arc::default(),
            hidden: false,
            quitting: false,
            settings: Config {
                transport_mode: TransportMode::Wifi,
                manual_ip: "192.168.100.100:47470".into(),
                ..Config::default()
            },
            settings_writer: SettingsWriter::default(),
            auto_pending: false,
            restored_session: None,
            restore_pending: false,
            restore_format_after_camera: None,
            microphone_requested: None,
            installer: Some(PathBuf::from(r"D:\FeatherCam\driver\install.ps1")),
            installer_error: false,
            adb_install: None,
            adb_install_error: None,
            next_driver_check: Instant::now(),
            usb: None,
            wifi: None,
            input_error: None,
            preview: None,
            controls: Controls::default(),
            fullscreen_preview: false,
            inspector_visible: true,
            diagnostics_open: false,
            guide_tab: None,
        };
        let snapshot = Snapshot {
            telemetry: Telemetry {
                connection_state: ConnectionState::Connected,
                transport_mode: TransportMode::Wifi,
                decoder_backend: Some(DecoderBackend::MediaFoundation),
                driver_registered: false,
                adb_available: Some(false),
                ffmpeg_available: Some(false),
                native_decoder_available: Some(false),
                actual_fps: 60.0,
                latency_ms: Some(999),
                bitrate_mbps: 12.0,
                battery_pct: Some(100),
                vcam_consumer_connected: true,
                ..Telemetry::default()
            },
            ..Snapshot::default()
        };
        (app, snapshot)
    }

    fn render_at(
        app: &mut Studio,
        ctx: &egui::Context,
        snapshot: &Snapshot,
        size: Vec2,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| app.render(ctx, snapshot),
        )
    }

    #[test]
    fn compact_studio_fits_the_minimum_window_and_caps_the_viewfinder_height() {
        let ctx = egui::Context::default();
        install(&ctx);
        let (mut app, snapshot) = studio_fixture();
        for size in [vec2(400.0, 580.0), vec2(460.0, 740.0), vec2(819.0, 740.0)] {
            let output = render_at(&mut app, &ctx, &snapshot, size);
            let viewfinder = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(shape)
                        if shape.stroke == LINE && shape.corner_radius == 10.into() =>
                    {
                        Some(shape.rect)
                    }
                    _ => None,
                })
                .expect("viewfinder outline was not painted");
            let height_limit = ((size.y - 52.0 - 32.0 - 24.0) * 0.44).max(200.0);
            let expected_height = (viewfinder.width() * 9.0 / 16.0).min(height_limit);
            assert!(viewfinder.width() > size.x - 45.0);
            assert!((viewfinder.height() - expected_height).abs() < 1.0);
            for shape in &output.shapes {
                let bounds = shape.shape.visual_bounding_rect();
                assert!(
                    bounds.left() >= -1.0 && bounds.right() <= size.x + 1.0,
                    "{bounds:?} at {size:?}"
                );
            }
        }
    }

    #[test]
    fn update_pill_fits_beside_the_connection_track() {
        let ctx = egui::Context::default();
        install(&ctx);
        let (mut app, mut snapshot) = studio_fixture();
        for tag in ["v99.1.0", "v99999.99999.9999999"] {
            app.updates = updates::Updates::with_published_tag(tag);
            for state in [ConnectionState::Disconnected, ConnectionState::Connected] {
                snapshot.telemetry.connection_state = state;
                for width in [400.0, 484.0, 600.0, 820.0] {
                    let output = render_at(&mut app, &ctx, &snapshot, vec2(width, 580.0));
                    let header = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 52.0));
                    let mut rects =
                        output
                            .shapes
                            .iter()
                            .filter_map(|clipped| match &clipped.shape {
                                egui::Shape::Rect(shape) if header.contains_rect(shape.rect) => {
                                    Some(shape)
                                }
                                _ => None,
                            });
                    let pill = rects
                        .clone()
                        .find(|shape| shape.fill == PRIMARY && shape.corner_radius == 99.into())
                        .expect("update pill was not painted");
                    let transport = rects
                        .find(|shape| {
                            shape.fill == SURFACE
                                && shape.stroke == LINE
                                && shape.corner_radius == 6.into()
                        })
                        .expect("transport track was not painted");
                    assert!(
                        pill.rect.right() < transport.rect.left(),
                        "{tag} at {width} ({state:?}): pill {:?}, transport {:?}",
                        pill.rect,
                        transport.rect,
                    );
                    assert!(transport.rect.width() < 110.0);
                    assert!(transport.rect.right() > width - 145.0);
                    assert!(!app.updates.is_open());
                }
            }
        }
    }

    #[test]
    fn disconnected_usb_setup_hint_fits_in_the_viewfinder() {
        let ctx = egui::Context::default();
        install(&ctx);
        let (mut app, mut snapshot) = studio_fixture();
        app.settings.transport_mode = TransportMode::Usb;
        snapshot.telemetry.connection_state = ConnectionState::Disconnected;
        let output = render_at(&mut app, &ctx, &snapshot, vec2(400.0, 580.0));
        let (hint, clip_rect) = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == USB_SETUP_HINT => {
                    Some((text.visual_bounding_rect(), clipped.clip_rect))
                }
                _ => None,
            })
            .expect("USB setup hint was not painted");
        assert!(
            clip_rect.contains_rect(hint),
            "{hint:?} exceeds {clip_rect:?}"
        );
        assert!(output.shapes.iter().any(|clipped| {
            matches!(&clipped.shape, egui::Shape::Rect(shape)
                if shape.stroke == LINE
                    && shape.corner_radius == 10.into()
                    && shape.rect.contains_rect(hint))
        }));
    }

    #[test]
    fn idle_viewfinder_opens_the_guide_for_the_selected_transport() {
        let ctx = egui::Context::default();
        install(&ctx);
        let (mut app, mut snapshot) = studio_fixture();
        let size = vec2(400.0, 580.0);
        let guide_button = |output: egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == "Setup guide" => {
                        let rect = text.visual_bounding_rect();
                        assert!(clipped.clip_rect.contains_rect(rect));
                        Some(rect.center())
                    }
                    _ => None,
                })
        };
        assert!(guide_button(render_at(&mut app, &ctx, &snapshot, size)).is_none());

        snapshot.telemetry.connection_state = ConnectionState::Disconnected;
        let pos = guide_button(render_at(&mut app, &ctx, &snapshot, size))
            .expect("setup guide button was not painted");
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| app.render(ctx, &snapshot),
            );
        }
        assert!(matches!(app.guide_tab, Some(GuideTab::Wifi)));
    }

    #[test]
    fn wide_studio_fits_both_feed_aspects_and_keeps_the_inspector_visible() {
        let ctx = egui::Context::default();
        install(&ctx);
        let (mut app, mut snapshot) = studio_fixture();
        app.settings.rotation_deg = 270;
        for size in [vec2(820.0, 740.0), vec2(1920.0, 1080.0)] {
            let rail = Rect::from_min_max(
                egui::pos2(size.x - 360.0, 52.0),
                egui::pos2(size.x, size.y - 32.0),
            );
            let stage = Rect::from_min_max(
                egui::pos2(16.0, 68.0),
                rail.left_bottom() - vec2(16.0, 16.0),
            );
            for (width, height) in [(64, 36), (36, 64)] {
                snapshot.preview = Some(Arc::new(DecodedFrame {
                    width,
                    height,
                    rgba: vec![255; (4 * width * height) as usize],
                    timestamp_ms: 0,
                }));
                let output = render_at(&mut app, &ctx, &snapshot, size);
                let (_, texture) = app.preview.as_ref().expect("preview was uploaded");
                let video = output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Mesh(mesh) if mesh.texture_id == texture.id() => {
                            let bounds = mesh.calc_bounds();
                            assert!(clipped.clip_rect.contains_rect(bounds), "{bounds:?}");
                            Some(bounds)
                        }
                        _ => None,
                    })
                    .expect("video was painted");
                assert!(
                    stage.contains_rect(video),
                    "{video:?} extends beyond {stage:?}"
                );
                assert!((video.center().x - stage.center().x).abs() < 1.0);
                let controls_height = 2.0 * (video.center().y - stage.center().y);
                assert!((20.0..50.0).contains(&controls_height));
                assert!(
                    (video.width() / video.height() - width as f32 / height as f32).abs() < 0.01
                );
                assert!(
                    video.width() > stage.width() - 3.0
                        || video.height() > stage.height() - controls_height - 3.0
                );

                let header_track = output
                    .shapes
                    .iter()
                    .find_map(|clipped| match &clipped.shape {
                        egui::Shape::Rect(shape)
                            if shape.fill == SURFACE
                                && shape.stroke == LINE
                                && shape.corner_radius == 6.into()
                                && shape.rect.bottom() < rail.top() =>
                        {
                            Some(shape.rect)
                        }
                        _ => None,
                    })
                    .expect("transport track was painted");
                assert!(header_track.width() < 110.0 && header_track.right() > size.x - 145.0);

                let mut visible_controls = vec!["Landscape", "Portrait", "Reset"];
                if size.y == 1080.0 {
                    visible_controls.extend(["Optics & phone", "Start in tray"]);
                }
                for name in visible_controls {
                    assert!(output.shapes.iter().any(|clipped| {
                        matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text() == name
                            && rail.contains_rect(text.visual_bounding_rect())
                            && clipped.clip_rect.contains_rect(text.visual_bounding_rect()))
                    }), "{name} is clipped at {size:?}");
                }
            }
        }
    }
}
