use super::widgets::*;
use eframe::egui::{Frame, Ui};
use feathercam_desktop::{
    protocol::{CameraCapability, ClientControl},
    transport::{PhoneCapabilities, Receiver},
    vcam::{FrameTransform, Rotation},
};

pub struct Controls {
    last_phone: Option<PhoneCapabilities>,
    transform: FrameTransform,
    optics: Optics,
    pub blackout: bool,
    bitrate: f32,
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

impl Default for Controls {
    fn default() -> Self {
        Self {
            last_phone: None,
            transform: FrameTransform::default(),
            optics: Optics::default(),
            blackout: false,
            bitrate: 6.0,
        }
    }
}

struct Preset {
    label: &'static str,
    width: u32,
    height: u32,
    fps: u32,
    bitrate: f32,
}

const PRESETS: [Preset; 4] = [
    Preset {
        label: "1080p 30",
        width: 1920,
        height: 1080,
        fps: 30,
        bitrate: 6.0,
    },
    Preset {
        label: "1080p 60",
        width: 1920,
        height: 1080,
        fps: 60,
        bitrate: 8.0,
    },
    Preset {
        label: "720p 30",
        width: 1280,
        height: 720,
        fps: 30,
        bitrate: 3.5,
    },
    Preset {
        label: "720p 60",
        width: 1280,
        height: 720,
        fps: 60,
        bitrate: 5.0,
    },
];

impl Controls {
    pub fn reset_phone(&mut self) {
        self.last_phone = None;
        self.optics = Optics::default();
        self.blackout = false;
        self.bitrate = 6.0;
    }

    pub fn synchronize_phone(&mut self, info: Option<&PhoneCapabilities>) {
        if let Some(info) = info
            && self.last_phone.as_ref() != Some(info)
        {
            self.bitrate = (info.bitrate_kbps as f32 / 1000.0).clamp(2.0, 12.0);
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

    pub fn show(&mut self, ui: &mut Ui, receiver: &Receiver, info: Option<&PhoneCapabilities>) {
        let active = info.and_then(|info| {
            info.cameras
                .iter()
                .find(|camera| camera.id == info.active_camera_id)
        });
        Frame::new()
            .fill(SURFACE)
            .corner_radius(10)
            .inner_margin(14)
            .show(ui, |ui| {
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
                                                && camera.id != info.active_camera_id
                                            {
                                                receiver.send_control(ClientControl::SetCamera {
                                                    camera_id: camera.id.clone(),
                                                });
                                            }
                                        }
                                    }
                                },
                            );
                        });
                        ui.label(label("Lens"));
                    });
                });
                ui.add_enabled_ui(info.is_some(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(label("Format"));
                        track(ui, |ui| {
                            for preset in PRESETS {
                                let selected = info.is_some_and(|info| {
                                    (info.width, info.height, info.fps)
                                        == (preset.width, preset.height, preset.fps)
                                });
                                if button(ui, preset.label, ButtonStyle::Segment(selected))
                                    .clicked()
                                    && !selected
                                {
                                    send_format(
                                        receiver,
                                        preset.width,
                                        preset.height,
                                        preset.fps,
                                        preset.bitrate,
                                    );
                                }
                            }
                        });
                    });
                    if slider(ui, "Bitrate", &mut self.bitrate, 2.0..=12.0, 0.1, |value| {
                        format!("{value:.1} Mbps")
                    }) && let Some(info) = info
                    {
                        send_format(receiver, info.width, info.height, info.fps, self.bitrate);
                    }
                });

                divider(ui);
                let previous = self.transform;
                ui.horizontal(|ui| {
                    heading(ui, "Framing");
                    right(ui, |ui| {
                        track(ui, |ui| {
                            if button(
                                ui,
                                "Mirror H",
                                ButtonStyle::Segment(self.transform.mirror_h),
                            )
                            .clicked()
                            {
                                self.transform.mirror_h = !self.transform.mirror_h;
                            }
                            if button(ui, "Flip V", ButtonStyle::Segment(self.transform.flip_v))
                                .clicked()
                            {
                                self.transform.flip_v = !self.transform.flip_v;
                            }
                            let (angle, next) = match self.transform.rotation {
                                Rotation::Deg0 => ("Rotate 0°", Rotation::Deg90),
                                Rotation::Deg90 => ("Rotate 90°", Rotation::Deg180),
                                Rotation::Deg180 => ("Rotate 180°", Rotation::Deg270),
                                Rotation::Deg270 => ("Rotate 270°", Rotation::Deg0),
                            };
                            if button(
                                ui,
                                angle,
                                ButtonStyle::Segment(self.transform.rotation != Rotation::Deg0),
                            )
                            .on_hover_text("Turn the video 90° clockwise")
                            .clicked()
                            {
                                self.transform.rotation = next;
                            }
                            if button(ui, "Reset", ButtonStyle::Segment(false)).clicked() {
                                self.transform = FrameTransform::default();
                            }
                        })
                    });
                });
                if self.transform != previous {
                    receiver.set_transform(self.transform);
                }

                divider(ui);
                heading(ui, "Optics & phone");
                ui.add_enabled_ui(info.is_some(), |ui| self.optics(ui, receiver, active));
            });
    }

    fn optics(&mut self, ui: &mut Ui, receiver: &Receiver, active: Option<&CameraCapability>) {
        let (mut af_lock, mut ae_lock, mut torch, mut ev_comp, mut zoom) =
            (None, None, None, None, None);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if button(ui, "Focus lock", ButtonStyle::Pill(self.optics.focus)).clicked() {
                self.optics.focus = !self.optics.focus;
                af_lock = Some(self.optics.focus);
            }
            if button(ui, "Exposure lock", ButtonStyle::Pill(self.optics.exposure)).clicked() {
                self.optics.exposure = !self.optics.exposure;
                ae_lock = Some(self.optics.exposure);
            }
            ui.add_enabled_ui(active.is_some_and(|camera| camera.has_torch), |ui| {
                if button(ui, "Torch", ButtonStyle::Pill(self.optics.torch)).clicked() {
                    self.optics.torch = !self.optics.torch;
                    torch = Some(self.optics.torch);
                }
            });
            if button(ui, "Phone blackout", ButtonStyle::Pill(self.blackout)).clicked() {
                self.toggle_blackout(receiver);
            }
        });
        if slider(
            ui,
            "Exposure",
            &mut self.optics.ev,
            -12.0..=12.0,
            1.0,
            |value| format!("{value:+.1} EV"),
        ) {
            ev_comp = Some(self.optics.ev as i32);
        }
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

fn send_format(receiver: &Receiver, width: u32, height: u32, fps: u32, bitrate: f32) {
    receiver.send_control(ClientControl::SetFormat {
        width,
        height,
        fps,
        bitrate_kbps: (bitrate * 1_000.0).round() as u32,
    });
}
