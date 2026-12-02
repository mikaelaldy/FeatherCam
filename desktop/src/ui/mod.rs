mod controls;
mod driver;
mod settings;
mod tray;
mod widgets;

use controls::Controls;
use eframe::egui::{
    self, Align, CentralPanel, Color32, Frame, Layout, Margin, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, TextureHandle, TopBottomPanel, Ui, ViewportCommand, vec2,
};
use feathercam_desktop::{
    config::Config,
    decoder::{DecodedFrame, DecoderBackend},
    protocol::{CameraCapability, ClientControl},
    transport::{
        ConnectionState, ConnectionTarget, PhoneCapabilities, Receiver, Snapshot, Telemetry,
        TransportMode, manual_address,
    },
    vcam::{UnityCaptureSink, VirtualCameraSink, is_unity_capture_registered},
};
use settings::SettingsWriter;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tray::{Action, Tray};
use widgets::*;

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
    show_requested: Arc<AtomicBool>,
    hidden: bool,
    quitting: bool,
    settings: Config,
    settings_writer: SettingsWriter,
    auto_pending: bool,
    restored_session: Option<u64>,
    restore_format_after_camera: Option<(String, Instant)>,
    installer: Option<PathBuf>,
    installer_error: bool,
    next_driver_check: Instant,
    usb: Option<String>,
    wifi: Option<String>,
    input_error: Option<&'static str>,
    preview: Option<(Arc<DecodedFrame>, TextureHandle)>,
    controls: Controls,
}

impl Studio {
    pub fn new(ctx: &egui::Context, show_requested: Arc<AtomicBool>) -> Self {
        let path = Config::path();
        let settings = path.as_deref().map(Config::load).unwrap_or_default();
        widgets::install(ctx);
        let tray = Tray::new(ctx)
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
        if let Some(error) = sink_error {
            receiver.report_webcam_error(error);
        }
        Self {
            receiver,
            tray,
            show_requested,
            hidden,
            quitting: false,
            usb: settings.last_usb_serial.clone(),
            settings,
            settings_writer: SettingsWriter::new(path),
            auto_pending: true,
            restored_session: None,
            restore_format_after_camera: None,
            installer: if registered {
                None
            } else {
                driver::find_installer()
            },
            installer_error: false,
            next_driver_check: Instant::now() + Duration::from_secs(2),
            wifi: None,
            input_error: None,
            preview: None,
            controls: Controls::default(),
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
        let (close, minimized) = ctx.input(|input| {
            (
                input.viewport().close_requested(),
                input.viewport().minimized == Some(true),
            )
        });
        if close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if !shown && (close || minimized) && !self.hidden {
            self.hidden = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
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
        if let Some(target) = target {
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
            TransportMode::Usb => self.usb.clone().map(ConnectionTarget::Usb),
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

        if self
            .restore_format_after_camera
            .as_ref()
            .is_some_and(|(camera_id, deadline)| {
                info.active_camera_id != *camera_id && Instant::now() < *deadline
            })
        {
            return;
        }
        self.restore_format_after_camera = None;
        if (info.width, info.height, info.fps) != self.settings.preset.format()
            || info.bitrate_kbps != self.settings.bitrate_kbps
        {
            self.receiver.send_control(self.settings.format_command());
        }
    }

    fn header(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        let can_disconnect = snapshot.telemetry.connection_state != ConnectionState::Disconnected;
        TopBottomPanel::top("connection")
            .exact_height(52.0)
            .frame(
                Frame::new()
                    .fill(SURFACE)
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(title("FeatherCam"));
                    dot(ui, signal(&snapshot.telemetry));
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
                            track(ui, |ui| {
                                for (mode, name) in
                                    [(TransportMode::Usb, "USB"), (TransportMode::Wifi, "Wi-Fi")]
                                {
                                    if button(
                                        ui,
                                        name,
                                        ButtonStyle::Segment(self.settings.transport_mode == mode),
                                    )
                                    .clicked()
                                    {
                                        self.settings.transport_mode = mode;
                                        self.input_error = None;
                                    }
                                }
                            });
                        });
                    });
                });
                hairline(ui, ui.min_rect().expand2(vec2(12.0, 8.0)), true);
            });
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
                        .map_or("No USB phone", |device| &device.label);
                    ui.add_enabled_ui(editable && !devices.is_empty(), |ui| {
                        combo(
                            ui,
                            "usb-device",
                            current,
                            (ui.available_width() - 128.0).min(300.0),
                            |ui| {
                                for device in devices {
                                    let name = match device.state.as_str() {
                                        "device" => device.label.clone(),
                                        "unauthorized" => {
                                            format!("{} · Allow USB debugging", device.label)
                                        }
                                        state => format!("{} · {state}", device.label),
                                    };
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
                    });
                    if button(ui, "Refresh", ButtonStyle::Secondary).clicked() {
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
                        focus(ui, &input, 6);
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
                for (missing, message, command) in [
                    (
                        missing_decoder,
                        "Install FFmpeg to decode the phone video.",
                        "scoop install ffmpeg",
                    ),
                    (
                        missing_adb,
                        "Install ADB to connect over USB.",
                        "scoop install adb",
                    ),
                ] {
                    if missing {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(label(message).color(INK));
                            copy_command(ui, command);
                        });
                    }
                }
            });
        ui.add_space(6.0);
    }

    fn viewfinder(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        let width = ui.available_width();
        let (stage, _) = ui.allocate_exact_size(vec2(width, width * 9.0 / 16.0), Sense::hover());
        if !ui.is_rect_visible(stage) {
            return;
        }
        ui.painter().rect_filled(stage, 10, BG);
        if let Some(frame) = &snapshot.preview {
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
            if let Some((frame, texture)) = &self.preview {
                let bounds = stage.shrink(1.0);
                let source = vec2(frame.width as f32, frame.height as f32);
                let scale = (bounds.width() / source.x).min(bounds.height() / source.y);
                let rect = Rect::from_center_size(bounds.center(), source * scale);
                let radius = if (bounds.size() - rect.size()).length() < 4.0 {
                    9.0
                } else {
                    0.0
                };
                rounded_image(ui, texture.id(), rect, radius);
            }
        } else {
            self.preview = None;
            let (message, hint) = match snapshot.telemetry.connection_state {
                ConnectionState::Reconnecting => {
                    ("Reconnecting...", "Keep FeatherCam open on your phone.")
                }
                ConnectionState::Connecting => {
                    ("Waiting for phone", "Keep FeatherCam open on your phone.")
                }
                ConnectionState::Connected => {
                    ("Waiting for phone", "Start the camera on your phone.")
                }
                ConnectionState::Disconnected
                    if self.settings.transport_mode == TransportMode::Wifi =>
                {
                    (
                        "Waiting for phone",
                        "Choose a phone or enter its IP address.",
                    )
                }
                ConnectionState::Disconnected => (
                    "Waiting for phone",
                    "Plug in your phone or switch to Wi-Fi.",
                ),
            };
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(stage.shrink(14.0))
                    .layout(Layout::top_down(Align::Center)),
                |ui| {
                    ui.add_space((stage.height() * 0.5 - 38.0).max(0.0));
                    heading(ui, message);
                    ui.label(label(hint));
                },
            );
        }
        ui.painter()
            .rect_stroke(stage, 10, LINE, StrokeKind::Inside);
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
                let compact = ui.available_width() < 410.0;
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
                    ui.label(label(if telemetry.vcam_consumer_connected {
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
                        let metrics = format!(
                            "{fps} fps · {} ms · {bitrate} Mbps · {}%",
                            telemetry.latency_ms.map_or("—".into(), |ms| ms.to_string()),
                            telemetry
                                .battery_pct
                                .map_or("—".into(), |percent| percent.to_string()),
                        );
                        ui.label(tabular(ui, &metrics, INK))
                            .on_hover_text("Estimated video latency and phone battery");
                    });
                });
            });
    }
    fn render(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        self.header(ctx, snapshot);
        Self::footer(ctx, &snapshot.telemetry, self.settings.transport_mode);
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(12))
            .show(ctx, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.devices(ui, snapshot);
                        self.guidance(ui, &snapshot.telemetry);
                        self.viewfinder(ui, snapshot);
                        let discovery_error = match self.settings.transport_mode {
                            TransportMode::Usb => snapshot.usb_error.as_deref(),
                            TransportMode::Wifi => snapshot.wifi_error.as_deref(),
                        };
                        if let Some(error) =
                            snapshot.telemetry.last_error.as_deref().or(discovery_error)
                        {
                            ui.label(label(error).color(INK));
                        }
                        ui.add_space(4.0);
                        self.controls.show(
                            ui,
                            &self.receiver,
                            snapshot.capabilities.as_ref(),
                            &mut self.settings,
                        );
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
        self.restore_phone_settings(&snapshot);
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
            self.settings_writer.save(&self.settings);
        }
        if !visible || minimized {
            if !self.quitting {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            return;
        }
        ctx.request_repaint_after(if snapshot.preview.is_some() {
            Duration::from_millis(16)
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
    fn studio_fits_the_minimum_window_and_keeps_a_sixteen_by_nine_viewfinder() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut app = Studio {
            receiver: Receiver::start(None, true),
            tray: None,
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
            restore_format_after_camera: None,
            installer: Some(PathBuf::from(r"D:\FeatherCam\driver\install.ps1")),
            installer_error: false,
            next_driver_check: Instant::now(),
            usb: None,
            wifi: None,
            input_error: None,
            preview: None,
            controls: Controls::default(),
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
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 580.0))),
                ..Default::default()
            },
            |ctx| app.render(ctx, &snapshot),
        );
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
        assert!(viewfinder.width() > 355.0);
        assert!((viewfinder.width() / viewfinder.height() - 16.0 / 9.0).abs() < 0.01);
        for shape in &output.shapes {
            let bounds = shape.shape.visual_bounding_rect();
            assert!(
                bounds.left() >= -1.0 && bounds.right() <= 401.0,
                "{bounds:?}"
            );
        }
    }
}
