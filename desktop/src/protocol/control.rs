use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ClientControl {
    GetCapabilities,
    SetCamera {
        camera_id: String,
    },
    SetFormat {
        width: u32,
        height: u32,
        fps: u32,
        bitrate_kbps: u32,
    },
    SetControl {
        #[serde(skip_serializing_if = "Option::is_none")]
        af_lock: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ae_lock: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ev_comp: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        zoom: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        torch: Option<bool>,
    },
    RequestKeyframe,
    SetBlackout {
        enabled: bool,
    },
    SetMicrophone {
        enabled: bool,
    },
}

impl ClientControl {
    pub fn to_json(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraCapability {
    pub id: String,
    pub facing: String,
    pub label: String,
    pub max_zoom: f32,
    pub has_torch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_focus_lock: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_exposure_lock: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure_range: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supported_formats: Option<Vec<[u32; 3]>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ServerControl {
    Capabilities {
        cameras: Vec<CameraCapability>,
        active_camera_id: String,
        width: u32,
        height: u32,
        fps: u32,
        bitrate_kbps: u32,
        battery_pct: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_rotation: Option<u16>,
        /// The phone app can stream its microphone when asked with `set_microphone`.
        #[serde(default)]
        microphone: bool,
    },
    Status {
        ok: bool,
        message: String,
    },
    MicrophoneStatus {
        enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

impl ServerControl {
    pub fn from_json(payload: &[u8]) -> serde_json::Result<Self> {
        serde_json::from_slice(payload)
    }
}
