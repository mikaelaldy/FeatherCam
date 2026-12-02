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
    pub fn new(ctx: &egui::Context, hwnd: isize) -> Result<Self, Box<dyn std::error::Error>> {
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
        let rgba: &[u8; 32 * 32 * 4] = include_bytes!("../../assets/icon-32.rgba");
        let icon = TrayIconBuilder::new()
            .with_tooltip("FeatherCam")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(true)
            .with_icon(Icon::from_rgba(rgba.to_vec(), 32, 32)?)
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
                crate::wake_studio(hwnd, matches!(action, Action::Show | Action::Quit));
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
