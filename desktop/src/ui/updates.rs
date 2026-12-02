use eframe::egui;
use std::{os::windows::process::CommandExt, process::Command, sync::mpsc, thread};

const LATEST: &str = "https://api.github.com/repos/mikaelaldy/FeatherCam/releases/latest";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub(super) struct Updates {
    pub open: bool,
    pending: Option<mpsc::Receiver<Result<String, String>>>,
    result: Option<Result<String, String>>,
}

fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        *n = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn latest() -> Result<String, String> {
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
    pub fn check(&mut self, ctx: &egui::Context) {
        self.open = true;
        if self.pending.is_some() {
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

    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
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
        egui::Window::new("FeatherCam updates")
            .open(&mut self.open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!("Desktop version {VERSION}"));
                if self.pending.is_some() {
                    ui.label("Checking GitHub Releases…");
                }
                if let Some(result) = &self.result {
                    match result {
                        Ok(tag) if version(tag) > version(VERSION) => {
                            ui.label(format!("Update available: {tag}"));
                            ui.hyperlink_to(
                                "View update",
                                format!(
                                    "https://github.com/mikaelaldy/FeatherCam/releases/tag/{tag}"
                                ),
                            );
                        }
                        Ok(tag) => {
                            ui.label(format!(
                                "Latest published release: {tag}. You’re up to date."
                            ));
                        }
                        Err(reason) => {
                            ui.label(reason);
                            ui.hyperlink_to(
                                "Open releases",
                                "https://github.com/mikaelaldy/FeatherCam/releases",
                            );
                        }
                    }
                }
            });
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
}
