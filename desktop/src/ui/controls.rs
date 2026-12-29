use super::widgets::*;
use eframe::egui::{CollapsingHeader, Grid, Label, Ui, vec2};
use feathercam_desktop::{
    config::{Config, Preset},
    protocol::{CameraCapability, ClientControl},
    transport::{ConnectionState, PhoneCapabilities, Receiver, Snapshot},
    vcam::{FrameTransform, Rotation},
};

#[derive(Default)]
pub struct Controls {
    last_phone: Option<PhoneCapabilities>,
    optics: Optics,
    pub blackout: bool,
}

struct Optics {
    focus: bool,
    exposure: bool,
    torch: bool,
    ev: f32,
    zoom: f32,
}

impl Default for Optics {
    fn default() -> Self {
        Self {
            focus: false,
            exposure: false,
            torch: false,
            ev: 0.0,
            zoom: 1.0,
        }
    }
}

impl Controls {
    pub fn reset_phone(&mut self) {
        self.last_phone = None;
        self.optics = Optics::default();
        self.blackout = false;
    }

    pub fn synchronize_phone(&mut self, info: Option<&PhoneCapabilities>) {
        if let Some(info) = info
            && self.last_phone.as_ref() != Some(info)
        {
            if self
                .last_phone
                .as_ref()
                .is_none_or(|old| old.active_camera_id != info.active_camera_id)
            {
                self.optics = Optics::default();
            }
            self.last_phone = Some(info.clone());
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        receiver: &Receiver,
        snapshot: &Snapshot,
        settings: &mut Config,
    ) {
        let info = snapshot.capabilities.as_ref();
        let active = info.and_then(|info| {
            info.cameras
                .iter()
                .find(|camera| camera.id == info.active_camera_id)
        });
        ui.scope(|ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                heading(ui, "Camera & format");
                right(ui, |ui| {
                    ui.add_enabled_ui(info.is_some(), |ui| {
                        combo(
                            ui,
                            "lens",
                            active.map_or("No phone connected", |camera| &camera.label),
                            152.0,
                            |ui| {
                                if let Some(info) = info {
                                    for camera in &info.cameras {
                                        if ui
                                            .selectable_label(
                                                camera.id == info.active_camera_id,
                                                body(&camera.label),
                                            )
                                            .clicked()
                                        {
                                            settings.preferred_camera_id = Some(camera.id.clone());
                                            if camera.id != info.active_camera_id {
                                                receiver.send_control(ClientControl::SetCamera {
                                                    camera_id: camera.id.clone(),
                                                });
                                            }
                                        }
                                    }
                                }
                            },
                        );
                    });
                    ui.label(label("Lens"));
                });
            });
            ui.horizontal(|ui| {
                ui.label(label("Format"));
                track(ui, |ui| {
                    for preset in Preset::ALL {
                        let selected = settings.preset == preset;
                        if button(ui, preset.label(), ButtonStyle::Segment(selected)).clicked()
                            && !selected
                        {
                            settings.preset = preset;
                            settings.bitrate_kbps = preset.default_bitrate();
                            if info.is_some() {
                                receiver.send_control(settings.format_command(
                                    info.is_some_and(|phone| phone.width < phone.height),
                                ));
                            }
                        }
                    }
                });
            });
            let mut bitrate = settings.bitrate_kbps as f32 / 1000.0;
            let committed = slider(ui, "Bitrate", &mut bitrate, 2.0..=12.0, 0.1, |value| {
                format!("{value:.1} Mbps")
            });
            settings.bitrate_kbps = (bitrate * 1000.0).round() as u32;
            if committed && info.is_some() {
                receiver.send_control(
                    settings.format_command(info.is_some_and(|phone| phone.width < phone.height)),
                );
            }

            divider(ui);
            Self::orientation_and_framing(ui, receiver, settings, info);

            divider(ui);
            CollapsingHeader::new("Optics & phone")
                .default_open(true)
                .show(ui, |ui| {
                    ui.add_enabled_ui(info.is_some(), |ui| self.optics(ui, receiver, active));
                })
                .header_response
                .on_hover_text("Adjust the active phone lens, zoom, exposure, and screen");
            divider(ui);
            ui.horizontal(|ui| {
                toggle(ui, "Auto-connect", &mut settings.auto_connect)
                    .on_hover_text("Connect to the saved phone when FeatherCam opens");
                toggle(ui, "Start in tray", &mut settings.start_minimized)
                    .on_hover_text("Open in the system tray on the next launch");
            });
            divider(ui);
            Self::microphone(ui, receiver, snapshot, settings);
        });
    }

    fn microphone(ui: &mut Ui, receiver: &Receiver, snapshot: &Snapshot, settings: &mut Config) {
        let telemetry = &snapshot.telemetry;
        ui.horizontal(|ui| {
            heading(ui, "Microphone");
            right(ui, |ui| {
                if button(
                    ui,
                    "Phone mic",
                    ButtonStyle::Pill(settings.phone_microphone),
                )
                .on_hover_text("Stream the phone's microphone to this PC")
                .clicked()
                {
                    settings.phone_microphone = !settings.phone_microphone;
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(label("Play through"));
            let current = settings
                .audio_output
                .clone()
                .unwrap_or_else(|| "System default".into());
            let width = (ui.available_width() - 120.0).max(70.0);
            combo(ui, "audio-output", &current, width, |ui| {
                if ui
                    .selectable_label(settings.audio_output.is_none(), body("System default"))
                    .clicked()
                {
                    settings.audio_output = None;
                }
                for device in &snapshot.audio.devices {
                    let selected = settings.audio_output.as_deref() == Some(device.as_str());
                    if ui.selectable_label(selected, body(device)).clicked() {
                        settings.audio_output = Some(device.clone());
                    }
                }
            });
            if button(ui, "Refresh", ButtonStyle::SegmentAction).clicked() {
                receiver.refresh_audio_devices();
            }
        });
        let connected = telemetry.connection_state == ConnectionState::Connected;
        let available = telemetry.audio_available;
        if !settings.phone_microphone {
            ui.label(label(
                "Off. Turn on Phone mic to send the phone microphone to this PC.",
            ));
            return;
        }
        if let Some(error) = &telemetry.audio_error {
            ui.add(Label::new(label(error).color(INK)).wrap());
        }
        if telemetry.audio_enabled {
            let status = match snapshot.audio.active.as_deref() {
                Some(device) => format!("Streaming from phone to {device}"),
                None => "Streaming from phone".into(),
            };
            ui.horizontal_wrapped(|ui| {
                dot(ui, SAGE);
                ui.label(label(status).color(INK));
            });
            bar(ui, telemetry.audio_level, SAGE);
        } else if !connected {
            ui.label(label("Connect a phone to use its microphone."));
        } else if available == Some(false) {
            ui.label(
                label("Update the FeatherCam app on your phone to stream its microphone.")
                    .color(INK),
            );
        } else if telemetry.audio_error.is_none() && available.is_some() {
            ui.label(label("Starting the phone microphone..."));
        }
        if let Some(error) = &snapshot.audio.error {
            ui.add(Label::new(label(error).color(INK)).wrap());
        }
        let effective_output = snapshot
            .audio
            .active
            .as_deref()
            .or(settings.audio_output.as_deref());
        if effective_output.is_some_and(is_virtual_audio) {
            ui.label(label(
                "The cable's output appears as a microphone in OBS, Zoom, or Discord.",
            ));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(label("To use it as a mic in OBS or Zoom, install"));
                ui.hyperlink_to(label("VB-CABLE").color(INK), "https://vb-audio.com/Cable/");
                ui.label(label("and choose CABLE Input here."));
            });
        }
    }

    fn orientation_and_framing(
        ui: &mut Ui,
        receiver: &Receiver,
        settings: &mut Config,
        info: Option<&PhoneCapabilities>,
    ) {
        heading(ui, "Orientation & framing");
        let previous = settings.transform();
        let mut transform = previous;
        let shown_rotation = if settings.auto_orientation {
            info.and_then(PhoneCapabilities::suggested_rotation)
                .unwrap_or(previous.rotation)
        } else {
            previous.rotation
        };
        let source_portrait = info.is_some_and(|phone| phone.width < phone.height);
        Grid::new("orientation-and-framing")
            .num_columns(2)
            .spacing(vec2(8.0, 4.0))
            .show(ui, |ui| {
                ui.label(label("Orientation"));
                track(ui, |ui| {
                    if button(ui, "Auto", ButtonStyle::Segment(settings.auto_orientation))
                        .on_hover_text("Use the phone orientation saved when its camera started")
                        .clicked()
                    {
                        settings.auto_orientation = true;
                    }
                    for (orientation, name) in [
                        (Orientation::Landscape, "Landscape"),
                        (Orientation::Portrait, "Portrait"),
                    ] {
                        let relative = if source_portrait {
                            orientation.opposite()
                        } else {
                            orientation
                        };
                        let selected = !settings.auto_orientation
                            && Orientation::from_rotation(transform.rotation) == relative;
                        if button(ui, name, ButtonStyle::Segment(selected)).clicked() {
                            settings.auto_orientation = false;
                            transform.rotation = relative.apply(shown_rotation);
                        }
                    }
                });
                ui.end_row();

                ui.label(label("Adjust"));
                track(ui, |ui| {
                    let angle = rotation_degrees(if settings.auto_orientation {
                        shown_rotation
                    } else {
                        transform.rotation
                    });
                    if button(
                        ui,
                        &format!("Rotate · {angle}°"),
                        ButtonStyle::SegmentAction,
                    )
                    .on_hover_text("Rotate 90° clockwise")
                    .clicked()
                    {
                        transform.rotation = next_rotation(if settings.auto_orientation {
                            shown_rotation
                        } else {
                            transform.rotation
                        });
                        settings.auto_orientation = false;
                    }
                    if button(ui, "Mirror H", ButtonStyle::Segment(transform.mirror_h)).clicked() {
                        transform.mirror_h = !transform.mirror_h;
                    }
                    if button(ui, "Flip V", ButtonStyle::Segment(transform.flip_v)).clicked() {
                        transform.flip_v = !transform.flip_v;
                    }
                    if button(ui, "Reset", ButtonStyle::SegmentAction).clicked() {
                        settings.auto_orientation = false;
                        transform = FrameTransform::default();
                    }
                });
                ui.end_row();
            });

        toggle(ui, "Request native portrait webcam", &mut settings.portrait_passthrough)
            .on_hover_text("Set the receiving app to the same portrait dimensions. Leave off to fit portrait inside a landscape webcam frame.");
        if transform != previous {
            settings.rotation_deg = rotation_degrees(transform.rotation);
            settings.mirror_h = transform.mirror_h;
            settings.flip_v = transform.flip_v;
            receiver.set_transform(transform);
        }
    }

    fn optics(&mut self, ui: &mut Ui, receiver: &Receiver, active: Option<&CameraCapability>) {
        let (mut af_lock, mut ae_lock, mut torch, mut ev_comp, mut zoom) =
            (None, None, None, None, None);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.add_enabled_ui(
                active.is_some_and(|camera| camera.has_focus_lock != Some(false)),
                |ui| {
                    if button(ui, "Focus lock", ButtonStyle::Pill(self.optics.focus))
                        .on_disabled_hover_text("This lens has no focus lock")
                        .clicked()
                    {
                        self.optics.focus = !self.optics.focus;
                        af_lock = Some(self.optics.focus);
                    }
                },
            );
            ui.add_enabled_ui(
                active.is_some_and(|camera| camera.has_exposure_lock != Some(false)),
                |ui| {
                    if button(ui, "Exposure lock", ButtonStyle::Pill(self.optics.exposure))
                        .on_disabled_hover_text("This lens has no exposure lock")
                        .clicked()
                    {
                        self.optics.exposure = !self.optics.exposure;
                        ae_lock = Some(self.optics.exposure);
                    }
                },
            );
            ui.add_enabled_ui(active.is_some_and(|camera| camera.has_torch), |ui| {
                if button(ui, "Torch", ButtonStyle::Pill(self.optics.torch))
                    .on_disabled_hover_text("This lens has no torch")
                    .clicked()
                {
                    self.optics.torch = !self.optics.torch;
                    torch = Some(self.optics.torch);
                }
            });
            if button(ui, "Phone blackout", ButtonStyle::Pill(self.blackout)).clicked() {
                self.toggle_blackout(receiver);
            }
        });
        let [low, high] =
            active.map_or([0, 0], |camera| camera.exposure_range.unwrap_or([-12, 12]));
        ui.add_enabled_ui(low < high, |ui| {
            if slider(
                ui,
                "Exposure compensation",
                &mut self.optics.ev,
                low as f32..=high as f32,
                1.0,
                |value| format!("{value:+.0} steps"),
            ) {
                ev_comp = Some(self.optics.ev as i32);
            }
        });
        let max_zoom = active.map_or(1.0, |camera| camera.max_zoom.max(1.0));
        ui.add_enabled_ui(max_zoom > 1.0, |ui| {
            if slider(
                ui,
                "Zoom",
                &mut self.optics.zoom,
                1.0..=max_zoom,
                0.1,
                |value| format!("{value:.1}×"),
            ) {
                zoom = Some(self.optics.zoom);
            }
        });
        if af_lock.is_some()
            || ae_lock.is_some()
            || torch.is_some()
            || ev_comp.is_some()
            || zoom.is_some()
        {
            receiver.send_control(ClientControl::SetControl {
                af_lock,
                ae_lock,
                ev_comp,
                zoom,
                torch,
            });
        }
    }

    pub fn toggle_blackout(&mut self, receiver: &Receiver) {
        self.blackout = !self.blackout;
        receiver.send_control(ClientControl::SetBlackout {
            enabled: self.blackout,
        });
    }
}

fn is_virtual_audio(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "cable input",
        "cable-a",
        "cable-b",
        "voicemeeter input",
        "voicemeeter aux input",
        "virtual cable",
        "virtual audio",
        "scream",
    ]
    .iter()
    .any(|needle| name.contains(needle))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Orientation {
    Landscape,
    Portrait,
}

impl Orientation {
    fn opposite(self) -> Self {
        match self {
            Self::Landscape => Self::Portrait,
            Self::Portrait => Self::Landscape,
        }
    }

    fn from_rotation(rotation: Rotation) -> Self {
        match rotation {
            Rotation::Deg0 | Rotation::Deg180 => Self::Landscape,
            Rotation::Deg90 | Rotation::Deg270 => Self::Portrait,
        }
    }

    fn apply(self, rotation: Rotation) -> Rotation {
        if self == Self::from_rotation(rotation) {
            return rotation;
        }
        match self {
            Self::Landscape => Rotation::Deg0,
            Self::Portrait => Rotation::Deg90,
        }
    }
}

fn rotation_degrees(rotation: Rotation) -> u16 {
    match rotation {
        Rotation::Deg0 => 0,
        Rotation::Deg90 => 90,
        Rotation::Deg180 => 180,
        Rotation::Deg270 => 270,
    }
}

fn next_rotation(rotation: Rotation) -> Rotation {
    match rotation {
        Rotation::Deg0 => Rotation::Deg90,
        Rotation::Deg90 => Rotation::Deg180,
        Rotation::Deg180 => Rotation::Deg270,
        Rotation::Deg270 => Rotation::Deg0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_orientation_preserves_matching_rotations_and_switches_to_upright() {
        use Rotation::*;

        for (rotation, landscape, portrait) in [
            (Deg0, Deg0, Deg90),
            (Deg90, Deg0, Deg90),
            (Deg180, Deg180, Deg90),
            (Deg270, Deg0, Deg270),
        ] {
            assert_eq!(Orientation::Landscape.apply(rotation), landscape);
            assert_eq!(Orientation::Portrait.apply(rotation), portrait);
        }
    }

    #[test]
    fn rotate_advances_clockwise_through_all_four_angles() {
        use Rotation::*;

        let mut rotation = Deg0;
        for expected in [Deg90, Deg180, Deg270, Deg0] {
            rotation = next_rotation(rotation);
            assert_eq!(rotation, expected);
        }
    }
}
