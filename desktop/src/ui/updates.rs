use super::widgets::*;
use eframe::egui;
use std::{os::windows::process::CommandExt, process::Command, sync::mpsc, thread};

const LATEST: &str = "https://api.github.com/repos/mikaelaldy/FeatherCam/releases/latest";
const RELEASES: &str = "https://github.com/mikaelaldy/FeatherCam/releases";
const VERSION: &str = env!("CARGO_PKG_VERSION");

type ReleaseResult = Result<String, String>;

#[derive(Default)]
pub(super) struct Updates {
    open: bool,
    pending: Option<mpsc::Receiver<ReleaseResult>>,
    result: Option<ReleaseResult>,
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        *n = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn latest() -> ReleaseResult {
    let root = std::env::var_os("SystemRoot").ok_or("Windows system directory unavailable.")?;
    let output = Command::new(std::path::PathBuf::from(root).join("System32/curl.exe"))
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--max-time",
            "12",
            "--user-agent",
            "FeatherCam",
            LATEST,
        ])
        .creation_flags(0x08000000)
        .output()
        .map_err(|_| "Windows curl could not start. Open the releases page to check manually.")?;
    if !output.status.success() {
        return Err("Could not reach GitHub. Check your connection and try again.".into());
    }
    let data: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "GitHub returned an unreadable release.")?;
    data["tag_name"]
        .as_str()
        .filter(|tag| version(tag).is_some())
        .map(str::to_owned)
        .ok_or_else(|| "GitHub returned an unrecognized release version.".into())
}

impl Updates {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_checking(&self) -> bool {
        self.pending.is_some()
    }

    pub fn available_tag(&self) -> Option<&str> {
        let tag = self.result.as_ref()?.as_ref().ok()?;
        (version(tag)? > version(VERSION)?).then_some(tag)
    }

    pub fn open(&mut self, ctx: &egui::Context) {
        self.open = true;
        if self.result.is_none() {
            self.check_silently(ctx);
        }
    }

    pub fn check(&mut self, ctx: &egui::Context) {
        self.open = true;
        self.check_silently(ctx);
    }

    pub fn check_silently(&mut self, ctx: &egui::Context) {
        if self.is_checking() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        self.result = None;
        self.pending = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(latest());
            wake.request_repaint();
        });
    }

    pub fn poll(&mut self) {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    self.result = Some(result);
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.result = Some(Err("Update check interrupted. Try again.".into()));
                    self.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let (color, status) = match &self.result {
            Some(Ok(_)) if self.available_tag().is_some() => (PRIMARY, "Update available"),
            Some(Ok(_)) => (SAGE, "You're up to date"),
            Some(Err(_)) => (DANGER, "Couldn't check for updates"),
            None => (MUTED, "Checking GitHub Releases…"),
        };
        let latest_tag = self
            .result
            .as_ref()
            .and_then(|release| release.as_ref().ok());
        let (download, retry) = (self.available_tag(), !self.is_checking());
        let modal = egui::Modal::new(egui::Id::new("updates"))
            .frame(
                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(LINE)
                    .corner_radius(10)
                    .inner_margin(16),
            )
            .show(ctx, |ui| {
                ui.set_width((ctx.screen_rect().width() - 64.0).min(400.0));
                ui.label(title("FeatherCam updates"));
                ui.horizontal(|ui| {
                    dot(ui, color);
                    heading(ui, status);
                });
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(RAISED)
                    .corner_radius(6)
                    .inner_margin(10)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for (name, value) in [
                            ("Installed", format!("v{VERSION}")),
                            (
                                "Latest release",
                                latest_tag.map_or_else(|| "—".into(), |tag| tag.to_owned()),
                            ),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(label(name));
                                right(ui, |ui| {
                                    ui.label(body(value));
                                });
                            });
                        }
                    });
                if let Some(Err(reason)) = &self.result {
                    ui.label(body(reason));
                }
                if download.is_some() || matches!(self.result, Some(Err(_))) {
                    ui.label(label(
                        "The Windows installer and Android APK are on GitHub Releases.",
                    ));
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    let action = if let Some(tag) = download {
                        Some(("Download update", format!("{RELEASES}/tag/{tag}")))
                    } else if matches!(self.result, Some(Err(_))) {
                        Some(("Open releases", RELEASES.into()))
                    } else {
                        None
                    };
                    if let Some((caption, url)) = action
                        && button(ui, caption, ButtonStyle::Primary).clicked()
                    {
                        ctx.open_url(egui::OpenUrl::new_tab(url));
                    }
                    let check_again = ui
                        .add_enabled_ui(retry, |ui| {
                            button(ui, "Check again", ButtonStyle::Secondary)
                        })
                        .inner
                        .clicked();
                    if button(ui, "Close", ButtonStyle::Secondary).clicked() {
                        ui.close();
                    }
                    check_again
                })
                .inner
            });
        if modal.inner {
            self.check_silently(ctx);
        }
        if modal.should_close() {
            self.open = false;
        }
    }
}

#[cfg(test)]
impl Updates {
    pub(super) fn with_published_tag(tag: &str) -> Self {
        Self {
            result: Some(Ok(tag.to_owned())),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "contacts GitHub Releases"]
    fn reads_published_release() {
        assert!(latest().is_ok());
    }

    #[test]
    fn compares_published_versions_numerically() {
        assert!(version("v0.10.0") > version("0.2.9"));
        assert_eq!(version("v0.2.0"), version("0.2.0"));
        for tag in ["latest", "v1.0", "v1.0.0-beta", "v1.0.0.1"] {
            assert_eq!(version(tag), None);
        }
        assert!(version(VERSION).is_some());
    }

    #[test]
    fn available_tag_only_reports_a_newer_release() {
        let mut updates = Updates::default();
        assert_eq!(updates.available_tag(), None);
        for tag in [VERSION, "v0.0.0", "unknown"] {
            updates.result = Some(Ok(tag.into()));
            assert_eq!(updates.available_tag(), None);
        }
        let [major, minor, patch] = version(VERSION).unwrap();
        let newer = format!("v{major}.{minor}.{}", patch + 1);
        updates.result = Some(Ok(newer.clone()));
        assert_eq!(updates.available_tag(), Some(newer.as_str()));
        updates.result = Some(Err("Offline".into()));
        assert_eq!(updates.available_tag(), None);
    }

    #[test]
    fn check_can_finish_while_modal_is_closed() {
        let (tx, rx) = mpsc::channel();
        let mut updates = Updates {
            pending: Some(rx),
            ..Updates::default()
        };
        updates.poll();
        assert!(updates.is_checking());
        assert!(updates.result.is_none());

        tx.send(Ok(VERSION.into())).unwrap();
        updates.poll();
        assert!(!updates.is_open());
        assert!(!updates.is_checking());
        assert_eq!(updates.result, Some(Ok(VERSION.into())));

        updates.open(&egui::Context::default());
        assert!(updates.is_open());
        assert!(!updates.is_checking());
    }

    #[test]
    fn interrupted_check_clears_pending_state() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let mut updates = Updates {
            pending: Some(rx),
            ..Updates::default()
        };
        updates.poll();
        assert!(!updates.is_open());
        assert!(!updates.is_checking());
        assert!(matches!(updates.result, Some(Err(_))));
    }
}
