use super::widgets::{PRIMARY, RAISED};
use eframe::egui;
use std::sync::mpsc::{self, Receiver};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

#[derive(Clone, Copy)]
pub enum Action {
    Show,
    SwitchLens,
    Blackout,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    events: Receiver<Action>,
    switch_lens: MenuItem,
    blackout: MenuItem,
}

impl Tray {
    pub fn new(ctx: &egui::Context) -> Result<Self, Box<dyn std::error::Error>> {
        let menu = Menu::new();
        let show = MenuItem::with_id("show", "Show window", true, None);
        let switch_lens = MenuItem::with_id("lens", "Switch front/back", false, None);
        let blackout = MenuItem::with_id("blackout", "Toggle blackout", false, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        menu.append_items(&[
            &show,
            &switch_lens,
            &blackout,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("FeatherCam")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .with_icon(Icon::from_rgba(icon_pixels(), 32, 32)?)
            .build()?;
        let (actions, events) = mpsc::channel();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let action = match event.id.as_ref() {
                "show" => Action::Show,
                "lens" => Action::SwitchLens,
                "blackout" => Action::Blackout,
                "quit" => Action::Quit,
                _ => return,
            };
            if actions.send(action).is_ok() {
                ctx.request_repaint();
            }
        }));
        Ok(Self {
            _icon: icon,
            events,
            switch_lens,
            blackout,
        })
    }

    pub fn action(&self) -> Option<Action> {
        self.events.try_recv().ok()
    }

    pub fn set_controls(&self, can_switch: bool, can_blackout: bool) {
        if self.switch_lens.is_enabled() != can_switch {
            self.switch_lens.set_enabled(can_switch);
        }
        if self.blackout.is_enabled() != can_blackout {
            self.blackout.set_enabled(can_blackout);
        }
    }
}

pub(super) fn icon_pixels() -> Vec<u8> {
    let dark = RAISED.to_array();
    let amber = PRIMARY.to_array();
    let mut pixels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 {
        for x in 0..32 {
            let mut covered = 0;
            let mut warm = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let dx = (x as f32 + (sx as f32 + 0.5) / 4.0 - 16.0).abs();
                    let dy = (y as f32 + (sy as f32 + 0.5) / 4.0 - 16.0).abs();
                    if (dx - 8.0).max(0.0).powi(2) + (dy - 8.0).max(0.0).powi(2) <= 36.0 {
                        covered += 1;
                        if dx * dx + dy * dy <= 56.25 {
                            warm += 1;
                        }
                    }
                }
            }
            for i in 0..3 {
                pixels.push(if covered == 0 {
                    0
                } else {
                    ((u16::from(dark[i]) * (covered - warm) + u16::from(amber[i]) * warm) / covered)
                        as u8
                });
            }
            pixels.push((covered * 255 / 16) as u8);
        }
    }
    pixels
}
