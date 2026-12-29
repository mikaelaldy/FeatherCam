mod devices;
mod pump;
mod queue;
mod session;

pub use devices::{UsbDevice, WifiDevice, manual_address};

use crate::{
    audio,
    decoder::{DecodedFrame, DecoderBackend},
    protocol::{CameraCapability, ClientControl},
    vcam::{FrameTransform, VirtualCameraSink},
};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const DEFAULT_PORT: u16 = 47470;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TransportMode {
    #[default]
    Usb,
    Wifi,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionTarget {
    Usb(String),
    Discovered(String),
    Manual(SocketAddr),
}

impl ConnectionTarget {
    fn mode(&self) -> TransportMode {
        match self {
            Self::Usb(_) => TransportMode::Usb,
            Self::Discovered(_) | Self::Manual(_) => TransportMode::Wifi,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Telemetry {
    pub connection_state: ConnectionState,
    pub transport_mode: TransportMode,
    pub actual_fps: f32,
    pub dropped_frames: u64,
    pub latency_ms: Option<u32>,
    pub bitrate_mbps: f32,
    pub decoder_backend: Option<DecoderBackend>,
    pub battery_pct: Option<u8>,
    pub vcam_consumer_connected: bool,
    pub driver_registered: bool,
    pub ffmpeg_available: Option<bool>,
    pub native_decoder_available: Option<bool>,
    pub adb_available: Option<bool>,
    pub last_error: Option<String>,
    /// Whether the connected phone app can stream its microphone.
    pub audio_available: Option<bool>,
    /// The phone confirmed that its microphone is streaming.
    pub audio_enabled: bool,
    /// Smoothed input level from the phone microphone, 0.0 to 1.0.
    pub audio_level: f32,
    /// The phone could not start or keep streaming its microphone.
    pub audio_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PhoneCapabilities {
    pub cameras: Vec<CameraCapability>,
    pub active_camera_id: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub output_rotation: Option<u16>,
    pub microphone: bool,
}

impl PhoneCapabilities {
    pub fn suggested_rotation(&self) -> Option<crate::vcam::Rotation> {
        use crate::vcam::Rotation;
        match self.output_rotation {
            Some(0) => Some(Rotation::Deg0),
            Some(90) => Some(Rotation::Deg90),
            Some(180) => Some(Rotation::Deg180),
            Some(270) => Some(Rotation::Deg270),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub telemetry: Telemetry,
    pub session_id: u64,
    pub capabilities: Option<PhoneCapabilities>,
    pub usb_devices: Vec<UsbDevice>,
    pub adb_path: Option<PathBuf>,
    pub wifi_devices: Vec<WifiDevice>,
    pub usb_error: Option<String>,
    pub wifi_error: Option<String>,
    pub connection_error: Option<String>,
    pub preview: Option<Arc<DecodedFrame>>,
    pub audio: audio::Status,
}

#[derive(Default)]
struct Shared {
    snapshot: Snapshot,
    queue: queue::FrameQueue,
    transform: FrameTransform,
    portrait_passthrough: bool,
    auto_orientation: bool,
    bytes_received: u64,
    frame_published_at: Option<Instant>,
    sink_error: Option<String>,
    network_error: Option<String>,
    decoder_error: Option<String>,
    phone_error: Option<String>,
    pings: VecDeque<(u32, Instant)>,
    last_peer_activity: Option<Instant>,
    rtt: Option<Duration>,
    audio: Option<audio::Handle>,
}

impl Shared {
    fn clear_video(&mut self) {
        self.snapshot.preview = None;
        self.snapshot.telemetry.actual_fps = 0.0;
        self.snapshot.telemetry.latency_ms = None;
        self.frame_published_at = None;
    }

    fn end_session(&mut self) {
        self.snapshot.session_id = self.snapshot.session_id.wrapping_add(1);
        self.queue = queue::FrameQueue::default();
        self.clear_video();
        self.snapshot.capabilities = None;
        self.snapshot.telemetry.battery_pct = None;
        self.snapshot.telemetry.decoder_backend = None;
        self.snapshot.telemetry.bitrate_mbps = 0.0;
        self.bytes_received = 0;
        self.pings.clear();
        self.last_peer_activity = None;
        self.rtt = None;
        self.decoder_error = None;
        self.phone_error = None;
        self.snapshot.telemetry.audio_available = None;
        self.snapshot.telemetry.audio_enabled = false;
        self.snapshot.telemetry.audio_error = None;
        if let Some(audio) = &self.audio {
            audio.clear();
        }
    }
}

enum Intent {
    Connect(ConnectionTarget),
    Disconnect,
    Control(ClientControl),
}

pub struct Receiver {
    shared: Arc<Mutex<Shared>>,
    audio: Option<audio::Handle>,
    stopping: Arc<AtomicBool>,
    intents: Option<SyncSender<Intent>>,
    usb_refresh: Option<SyncSender<()>>,
    workers: Vec<JoinHandle<()>>,
}

impl Receiver {
    /// Starts the receiver without an audio output. Used by tests and headless callers.
    pub fn start(sink: Option<Box<dyn VirtualCameraSink>>, driver_registered: bool) -> Self {
        Self::start_inner(sink, driver_registered, None)
    }

    /// Starts the receiver with the phone audio output engine for [device].
    pub fn start_with_audio(
        sink: Option<Box<dyn VirtualCameraSink>>,
        driver_registered: bool,
        device: Option<String>,
    ) -> Self {
        Self::start_inner(sink, driver_registered, Some(audio::start(device)))
    }

    fn start_inner(
        sink: Option<Box<dyn VirtualCameraSink>>,
        driver_registered: bool,
        audio: Option<audio::Handle>,
    ) -> Self {
        let mut state = Shared::default();
        state.snapshot.telemetry.driver_registered = driver_registered;
        state.audio = audio.clone();
        let shared = Arc::new(Mutex::new(state));
        let stopping = Arc::new(AtomicBool::new(false));
        let (intents, actions) = mpsc::sync_channel(32);
        let (usb_refresh, refresh) = mpsc::sync_channel(1);
        let workers = vec![
            worker(
                "feathercam-network",
                &shared,
                &stopping,
                move |shared, stopping| {
                    session::supervise(&shared, &stopping, &actions);
                },
            ),
            worker(
                "feathercam-video",
                &shared,
                &stopping,
                move |shared, stopping| {
                    pump::run(&shared, &stopping, sink);
                },
            ),
            worker(
                "feathercam-usb",
                &shared,
                &stopping,
                move |shared, stopping| devices::scan_usb(&shared, &stopping, refresh),
            ),
            worker("feathercam-mdns", &shared, &stopping, devices::browse_wifi),
            worker("feathercam-check", &shared, &stopping, |shared, _| {
                let native = crate::decoder::has_native_decoder();
                let mut command = crate::decoder::ffmpeg_command();
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
                }
                let available = command
                    .arg("-version")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success());
                let mut shared = shared.lock().unwrap();
                shared.snapshot.telemetry.native_decoder_available = Some(native);
                shared.snapshot.telemetry.ffmpeg_available = Some(available);
            }),
        ];
        Self {
            shared,
            audio,
            stopping,
            intents: Some(intents),
            usb_refresh: Some(usb_refresh),
            workers,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.shared.lock().unwrap();
        let mut snapshot = state.snapshot.clone();
        if let Some(audio) = &self.audio {
            snapshot.audio = audio.status();
            snapshot.telemetry.audio_level = audio.level();
        }
        snapshot.connection_error = state
            .network_error
            .as_ref()
            .or(state.decoder_error.as_ref())
            .or(state.phone_error.as_ref())
            .cloned();
        snapshot.telemetry.last_error = snapshot
            .connection_error
            .as_ref()
            .or(state.sink_error.as_ref())
            .cloned();
        snapshot
    }

    pub fn connect(&self, target: ConnectionTarget) {
        self.submit(Intent::Connect(target));
    }

    pub fn disconnect(&self) {
        self.submit(Intent::Disconnect);
    }

    pub fn send_control(&self, command: ClientControl) {
        self.submit(Intent::Control(command));
    }

    pub fn refresh_usb(&self) {
        let _ = self.usb_refresh.as_ref().unwrap().try_send(());
    }

    /// Choose the Windows output device for phone audio. `None` uses the system default.
    pub fn set_audio_output(&self, device: Option<String>) {
        if let Some(audio) = &self.audio {
            audio.set_device(device);
        }
    }

    pub fn refresh_audio_devices(&self) {
        if let Some(audio) = &self.audio {
            audio.refresh_devices();
        }
    }

    pub fn set_auto_orientation(&self, enabled: bool) {
        self.shared.lock().unwrap().auto_orientation = enabled;
    }

    pub fn set_portrait_passthrough(&self, enabled: bool) {
        self.shared.lock().unwrap().portrait_passthrough = enabled;
    }

    pub fn set_transform(&self, transform: FrameTransform) {
        self.shared.lock().unwrap().transform = transform;
    }

    pub fn set_driver_registered(&self, registered: bool) {
        self.shared
            .lock()
            .unwrap()
            .snapshot
            .telemetry
            .driver_registered = registered;
    }

    pub fn report_webcam_error(&self, message: String) {
        self.shared.lock().unwrap().sink_error = Some(message);
    }

    fn submit(&self, intent: Intent) {
        if self.intents.as_ref().unwrap().try_send(intent).is_err() {
            self.shared.lock().unwrap().network_error =
                Some("Connection commands are busy. Try again.".into());
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.intents.take();
        self.usb_refresh.take();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn worker(
    name: &str,
    shared: &Arc<Mutex<Shared>>,
    stopping: &Arc<AtomicBool>,
    task: impl FnOnce(Arc<Mutex<Shared>>, Arc<AtomicBool>) + Send + 'static,
) -> JoinHandle<()> {
    let shared = Arc::clone(shared);
    let stopping = Arc::clone(stopping);
    thread::Builder::new()
        .name(name.into())
        .spawn(move || task(shared, stopping))
        .expect("could not start FeatherCam worker")
}
