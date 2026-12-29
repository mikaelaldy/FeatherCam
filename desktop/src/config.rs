use crate::{
    protocol::ClientControl,
    transport::TransportMode,
    vcam::{FrameTransform, Rotation},
};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    #[serde(rename = "1080p30")]
    P1080p30,
    #[serde(rename = "1080p60")]
    P1080p60,
    #[serde(rename = "720p30")]
    P720p30,
    #[serde(rename = "720p60")]
    P720p60,
}

impl Preset {
    pub const ALL: [Self; 4] = [Self::P1080p30, Self::P1080p60, Self::P720p30, Self::P720p60];

    pub fn label(self) -> &'static str {
        match self {
            Self::P1080p30 => "1080p 30",
            Self::P1080p60 => "1080p 60",
            Self::P720p30 => "720p 30",
            Self::P720p60 => "720p 60",
        }
    }

    pub fn format(self) -> (u32, u32, u32) {
        match self {
            Self::P1080p30 => (1920, 1080, 30),
            Self::P1080p60 => (1920, 1080, 60),
            Self::P720p30 => (1280, 720, 30),
            Self::P720p60 => (1280, 720, 60),
        }
    }

    pub fn default_bitrate(self) -> u32 {
        match self {
            Self::P1080p30 => 6000,
            Self::P1080p60 => 8000,
            Self::P720p30 => 3500,
            Self::P720p60 => 5000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub transport_mode: TransportMode,
    pub last_usb_serial: Option<String>,
    pub manual_ip: String,
    pub preferred_camera_id: Option<String>,
    pub preset: Preset,
    pub bitrate_kbps: u32,
    pub mirror_h: bool,
    pub flip_v: bool,
    pub rotation_deg: u16,
    pub portrait_passthrough: bool,
    pub preview_fill: bool,
    pub auto_orientation: bool,
    pub auto_connect: bool,
    pub start_minimized: bool,
    pub phone_microphone: bool,
    pub audio_output: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            transport_mode: TransportMode::Usb,
            last_usb_serial: None,
            manual_ip: String::new(),
            preferred_camera_id: None,
            preset: Preset::default(),
            bitrate_kbps: Preset::default().default_bitrate(),
            mirror_h: false,
            flip_v: false,
            rotation_deg: 0,
            portrait_passthrough: false,
            preview_fill: false,
            auto_orientation: false,
            auto_connect: true,
            start_minimized: false,
            phone_microphone: false,
            audio_output: None,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        env::var_os("APPDATA")
            .filter(|directory| !directory.is_empty())
            .map(|directory| {
                PathBuf::from(directory)
                    .join("FeatherCam")
                    .join("config.json")
            })
    }

    pub fn load(path: &Path) -> Self {
        let mut config: Self = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        config.rotation_deg = match config.rotation_deg {
            90 | 180 | 270 => config.rotation_deg,
            _ => 0,
        };
        config.bitrate_kbps = config.bitrate_kbps.clamp(2000, 12000);
        config
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
        let directory = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(directory)?;
        let (temp, mut file) = loop {
            let id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let temp = directory.join(format!(".feathercam-{}-{id}.tmp", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
            {
                Ok(file) => break (temp, file),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        };
        let result = (|| {
            serde_json::to_writer_pretty(&mut file, self)?;
            file.write_all(b"\n")?;
            file.sync_all()
        })();
        drop(file);
        let result = result.and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub fn transform(&self) -> FrameTransform {
        FrameTransform {
            mirror_h: self.mirror_h,
            flip_v: self.flip_v,
            rotation: match self.rotation_deg {
                90 => Rotation::Deg90,
                180 => Rotation::Deg180,
                270 => Rotation::Deg270,
                _ => Rotation::Deg0,
            },
            bottom_up: false,
        }
    }

    pub fn source_format(&self, portrait: bool) -> (u32, u32, u32) {
        let (width, height, fps) = self.preset.format();
        if portrait {
            (height, width, fps)
        } else {
            (width, height, fps)
        }
    }

    pub fn format_command(&self, portrait: bool) -> ClientControl {
        let (width, height, fps) = self.source_format(portrait);
        ClientControl::SetFormat {
            width,
            height,
            fps,
            bitrate_kbps: self.bitrate_kbps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Read,
        time::{SystemTime, UNIX_EPOCH},
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                env::temp_dir().join(format!("feathercam-config-{}-{now}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn config_path(&self) -> PathBuf {
            self.0.join("config.json")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn round_trips_all_settings_as_readable_json() {
        let dir = TempDir::new();
        let path = dir.config_path();
        let config = Config {
            transport_mode: TransportMode::Wifi,
            last_usb_serial: Some("phone".into()),
            manual_ip: "192.168.1.12:47470".into(),
            preferred_camera_id: Some("3".into()),
            preset: Preset::P720p60,
            bitrate_kbps: 4300,
            mirror_h: true,
            flip_v: true,
            rotation_deg: 270,
            portrait_passthrough: true,
            preview_fill: true,
            auto_orientation: true,
            auto_connect: false,
            start_minimized: true,
            phone_microphone: true,
            audio_output: Some("CABLE Input".into()),
        };
        config.save(&path).unwrap();
        let json = fs::read_to_string(&path).unwrap();
        assert!(json.contains("\n  \"transport_mode\": \"Wifi\","));
        assert!(json.contains("\n  \"preset\": \"720p60\","));
        assert_eq!(Config::load(&path), config);
        assert_eq!(config.transform().rotation, Rotation::Deg270);
    }

    #[test]
    fn defaults_when_missing_or_corrupt_and_reads_partial_settings() {
        let dir = TempDir::new();
        let path = dir.config_path();
        assert_eq!(Config::load(&path), Config::default());
        for invalid in [b"{[".as_slice(), br#"{"transport_mode":"Bluetooth"}"#] {
            fs::write(&path, invalid).unwrap();
            assert_eq!(Config::load(&path), Config::default());
        }
        fs::write(&path, br#"{"start_minimized":true,"rotation_deg":10}"#).unwrap();
        assert_eq!(
            Config::load(&path),
            Config {
                start_minimized: true,
                ..Config::default()
            }
        );
    }

    #[test]
    fn atomically_replaces_existing_json_and_cleans_up_failed_replacements() {
        let dir = TempDir::new();
        let path = dir.config_path();
        let original = Config::default();
        original.save(&path).unwrap();
        let mut old_handle = fs::File::open(&path).unwrap();
        let updated = Config {
            auto_connect: false,
            ..Config::default()
        };
        updated.save(&path).unwrap();
        let mut old_bytes = Vec::new();
        old_handle.read_to_end(&mut old_bytes).unwrap();
        assert_eq!(
            serde_json::from_slice::<Config>(&old_bytes).unwrap(),
            original
        );
        assert_eq!(Config::load(&path), updated);
        drop(old_handle);

        let blocked = dir.0.join("directory");
        fs::create_dir(&blocked).unwrap();
        assert!(updated.save(&blocked).is_err());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }
}
