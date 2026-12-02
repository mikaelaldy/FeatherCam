use feathercam_desktop::config::Config;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Default)]
pub struct SettingsWriter {
    sender: Option<Sender<Config>>,
    worker: Option<JoinHandle<()>>,
}

impl SettingsWriter {
    pub fn new(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Self::default();
        };
        let (sender, updates) = mpsc::channel::<Config>();
        let worker = thread::Builder::new()
            .name("feathercam-settings".into())
            .spawn(move || {
                while let Ok(mut latest) = updates.recv() {
                    while let Ok(newer) = updates.recv_timeout(Duration::from_millis(250)) {
                        latest = newer;
                    }
                    if let Err(error) = latest.save(&path) {
                        tracing::warn!(%error, "could not save FeatherCam settings");
                    }
                }
            });
        match worker {
            Ok(worker) => Self {
                sender: Some(sender),
                worker: Some(worker),
            },
            Err(error) => {
                tracing::warn!(%error, "could not start FeatherCam settings writer");
                Self::default()
            }
        }
    }

    pub fn save(&self, config: &Config) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(config.clone());
        }
    }
}

impl Drop for SettingsWriter {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
