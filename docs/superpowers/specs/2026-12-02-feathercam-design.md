# FeatherCam — Design Specification

**Date:** 2026-12-02  
**Project Root:** `D:\side projects\FeatherCam`  
**Target Environment:** Windows 10 (64-bit, e.g. Windows 10 IoT Enterprise LTSC Build 19044) + Android 8.0+ (API 26+)  
**Scope:** Lightweight, HD, watermark-free Android-to-Windows virtual webcam (video-only for v1; microphone stays on laptop) supporting both USB cable and Wi-Fi connections.

---

## 1. Goals & Non-Goals

### Goals
1. **Lightweight footprint:** Native Rust desktop receiver (~15–25 MB RAM idle, no Electron, no Visual Studio Build Tools) and minimal native Kotlin Android APK (`< 3 MB`, zero heavy third-party camera SDKs).
2. **True HD, zero watermark:** Crisp 1080p @ 30fps or 60fps (plus 720p presets) via hardware H.264 encoding on Android and D3D11VA hardware decoding on Windows.
3. **System-wide Windows 10 virtual webcam:** Exposes a standard DirectShow webcam visible in OBS, Artcraft, Zoom, Discord, Chrome/Edge, and other desktop apps.
4. **Dual transport (USB + Wi-Fi):** Seamless switching between USB cable (`adb forward`, zero Wi-Fi lag + phone charging) and Wi-Fi LAN (mDNS auto-discovery + manual IP / QR fallback) over one unified protocol.
5. **Full camera control & thermal safety:** Switch front, back, ultrawide, or telephoto lenses remotely from the laptop; control focus lock, exposure lock, EV bias, zoom, torch/flash, mirror/flip/rotate; and support an AMOLED Blackout Mode on the phone to prevent overheating during long recordings.
6. **Recording-safe resilience:** Automatic reconnect on cable unplug or Wi-Fi hiccups without dropping the virtual webcam handle in recording software.

### Non-Goals (v1)
- Phone microphone / audio pass-through (laptop/external mic is used; can be added in v2 on the same framed socket).
- macOS or Linux desktop receivers (architecture uses clean traits so future ports are straightforward, but v1 targets Windows 10).
- iOS companion app.
- Cloud relay or remote streaming outside the local network / USB cable.

---

## 2. System Architecture

### 2.1 End-to-End Pipeline

```text
[Android Phone — Native Kotlin APK]
  Camera2 (Front / Back / Ultrawide / Telephoto)
     │  (zero-copy GPU Surface)
     ▼
  MediaCodec Hardware H.264 Encoder (Baseline, CBR, Low-Latency, no B-frames)
     │
     ▼  Unified 9-Byte Framed Binary + JSON Control Stream (TCP port 47470)
     ├── USB Cable: desktop auto-runs `adb forward tcp:47470 tcp:47470`
     └── Wi-Fi LAN: mDNS (`_feathercam._tcp`) auto-discovery or IP/QR connect
     │
     ▼
[Windows 10 Laptop — Native Rust Desktop App]
  Transport Manager (USB/Wi-Fi connect, auto-reconnect, stale-frame dropping)
     │
     ▼
  Decoder (`FrameDecoder` trait → FFmpeg D3D11VA hardware H.264 decode, CPU fallback)
     │  (decoded BGRA/RGBA frames in double-buffered latest-frame slot)
     ├──► VirtualCam Sink (`UnityCaptureSink` → Named Shared Memory → DirectShow Webcam)
     └──► Native `egui` UI (60fps GPU preview, camera controls, stats, minimize to tray)
```

### 2.2 Repository Layout

```text
D:\side projects\FeatherCam\
├── desktop/                     # Rust desktop application workspace
│   ├── Cargo.toml
│   ├── .cargo/config.toml       # Points x86_64-pc-windows-gnu linker to Scoop MinGW
│   └── src/
│       ├── main.rs              # App entry, startup checks, thread wiring
│       ├── protocol/            # Pure Rust 9-byte binary framing + JSON control schema
│       ├── transport/           # USB (`adb forward`) + Wi-Fi (`mdns-sd` + TCP) manager
│       ├── decoder/             # `FrameDecoder` trait + `FfmpegDecoder` (D3D11VA + fallback)
│       ├── vcam/                # `VirtualCameraSink` trait + `UnityCaptureSink` + transforms
│       └── ui/                  # `egui`/`eframe` control window + Windows system tray
├── android/                     # Minimal Kotlin Gradle project (Camera2 + MediaCodec)
│   ├── build.gradle.kts
│   ├── settings.gradle.kts
│   └── app/src/main/java/com/feathercam/
│       ├── MainActivity.kt      # Status UI + 1-tap AMOLED Blackout overlay
│       ├── StreamService.kt     # Foreground service (`camera`) lifecycle coordinator
│       ├── CameraController.kt  # Camera2 lens enumeration, surfaces, AF/AE/zoom/torch
│       ├── VideoEncoder.kt      # MediaCodec Surface H.264 low-latency encoder
│       ├── StreamServer.kt      # Single-port TCP server + 9-byte protocol framing
│       └── DiscoveryManager.kt  # Android NSD (`_feathercam._tcp`) broadcaster
├── driver/                      # Windows 10 DirectShow virtual camera helper
│   ├── install.ps1              # Downloads/verifies & registers UnityCaptureFilter64.dll
│   └── uninstall.ps1            # Unregisters UnityCaptureFilter64.dll cleanly
├── tools/                       # Dev/test utilities
│   └── mock_sender.ps1          # Localhost FFmpeg testsrc2 sender in FeatherCam framing
└── docs/
    └── superpowers/
        └── specs/
            └── 2026-12-02-feathercam-design.md
```

---

## 3. Unified Wire Protocol

A single persistent TCP connection (default port `47470`, `TCP_NODELAY = true`) carries both video frames and JSON control messages. Both USB (`127.0.0.1:47470` via `adb forward`) and Wi-Fi (`<phone-ip>:47470`) use this exact protocol.

### 3.1 Binary Frame Envelope (9-Byte Big-Endian Header)

| Offset | Size | Field | Description |
| :--- | :--- | :--- | :--- |
| `0` | 1 byte | `msg_type` | `0x01` H.264 Config (SPS/PPS), `0x02` H.264 IDR Keyframe, `0x03` H.264 Delta Frame, `0x04` JSON Control, `0x05` Heartbeat Ping/Pong |
| `1` | 4 bytes | `length` | Payload length in bytes (`u32`, big-endian; hard max `4 MiB` guard against corrupted streams) |
| `5` | 4 bytes | `timestamp_ms` | Monotonic sender timestamp in milliseconds (`u32`, wrapping) for latency/FPS metrics |
| `9` | `length` bytes | `payload` | Raw Annex-B H.264 NAL unit(s) or UTF-8 JSON |

### 3.2 Control Messages (`msg_type = 0x04`)

All control messages are UTF-8 JSON objects with an `"op"` field.

**Desktop → Android:**
- `{"op": "get_capabilities"}` — Requests camera list, supported resolutions/FPS, zoom bounds, and current state.
- `{"op": "set_camera", "camera_id": "0"}` — Switches active physical/logical camera (front, back wide, ultrawide, telephoto).
- `{"op": "set_format", "width": 1920, "height": 1080, "fps": 30, "bitrate_kbps": 6000}` — Reconfigures Camera2 + MediaCodec output.
- `{"op": "set_control", "af_lock": true, "ae_lock": true, "ev_comp": 0, "zoom": 1.0, "torch": false}` — Applies live Camera2 repeating-request settings without restarting the encoder (all fields optional; only supplied fields change).
- `{"op": "request_keyframe"}` — Triggers immediate `KEY_REQUEST_SYNC_FRAME` + resends cached SPS/PPS.
- `{"op": "set_blackout", "enabled": true}` — Remotely toggles phone Blackout Mode.

**Android → Desktop:**
- `{"op": "capabilities", "cameras": [{"id": "0", "facing": "back", "label": "Back Wide", "max_zoom": 8.0, "has_torch": true}, ...], "active_camera_id": "0", "width": 1920, "height": 1080, "fps": 30, "bitrate_kbps": 6000, "battery_pct": 84}`
- `{"op": "status", "ok": true, "message": "..."}` — Acknowledgment or structured error (e.g., torch unavailable on front camera).

---

## 4. Component Design

### 4.1 Android App (`android/`)

#### `CameraController`
- Uses `CameraManager` (`Camera2`) to enumerate cameras, identifying front, back main, ultrawide, and telephoto lenses via `LENS_FACING` and `LENS_INFO_AVAILABLE_FOCAL_LENGTHS`.
- Builds a `CameraCaptureSession` with `TEMPLATE_RECORD`.
- Target surfaces:
  - Normal mode: `[encoderSurface, previewSurface]`.
  - Blackout mode: `[encoderSurface]` only (detaching preview eliminates unnecessary GPU composition and display draw).
- Locks `CONTROL_AE_TARGET_FPS_RANGE` to `[fps, fps]` (falling back to closest supported fixed range if a device only supports `[30, 30]` on ultrawide).
- Applies zoom (`CONTROL_ZOOM_RATIO` on API 30+, fallback `SCALER_CROP_REGION` on API 26–29), AF lock (`CONTROL_AF_MODE`), AE lock (`CONTROL_AE_LOCK`), EV compensation (`CONTROL_AE_EXPOSURE_COMPENSATION`), and torch (`FLASH_MODE_TORCH`) live via updated repeating capture requests.

#### `VideoEncoder`
- Configures `MediaCodec` for `video/avc` (`COLOR_FormatSurface`) with:
  - `KEY_PROFILE = AVCProfileBaseline` (disables B-frames to eliminate frame-reordering latency).
  - `KEY_BITRATE_MODE = BITRATE_MODE_CBR` (steady latency and predictable USB/Wi-Fi throughput).
  - `KEY_I_FRAME_INTERVAL = 1` (1-second GOP for fast recovery).
  - `KEY_LOW_LATENCY = 1` on Android 11+ (API 30+).
  - Default presets: `1920×1080 @ 30fps (6 Mbps)`, `1920×1080 @ 60fps (8 Mbps)`, `1280×720 @ 30fps (3.5 Mbps)`, `1280×720 @ 60fps (5 Mbps)`.
- Extracts `BUFFER_FLAG_CODEC_CONFIG` (SPS/PPS), caches it, and emits it as `0x01` whenever a client connects or format changes.
- Emits IDR frames (`BUFFER_FLAG_KEY_FRAME`) as `0x02` and P-frames as `0x03` directly on the asynchronous `MediaCodec.Callback` handler thread.

#### `StreamServer` & `DiscoveryManager`
- Hosted inside `StreamService` (Android Foreground Service with `foregroundServiceType="camera"` and persistent lightweight notification showing active status + Stop action).
- Accepts one active desktop client at a time (a new connection cleanly replaces a stale/half-open previous socket).
- Sets `tcpNoDelay = true` and `sendBufferSize = 256 * 1024` so the Android kernel never buffers seconds of stale video during Wi-Fi congestion.
- Broadcasts `_feathercam._tcp.` via Android `NsdManager` on port `47470` with device model name in service metadata.

#### `MainActivity`
- Ultra-minimal dark UI: Start/Stop toggle, connection badge (`Waiting` / `USB` / `Wi-Fi`), local IP + QR code (scannable/readable for manual Wi-Fi), quick lens flip, and **Blackout Mode** button (full-screen `#000000` overlay, `screenBrightness = 0.01f`, `FLAG_KEEP_SCREEN_ON`, double-tap to wake).

### 4.2 Rust Desktop App (`desktop/`)

#### `protocol` Module
- Zero platform dependencies; implements synchronous and async framing readers/writers plus `serde`-backed control structs.
- Enforces payload bounds (`<= 4 MiB`) and clean EOF/error reporting.

#### `transport` Module
- **USB Mode:** Runs `adb devices` periodically to detect attached Android devices; runs `adb -s <serial> forward tcp:47470 tcp:47470` automatically and connects to `127.0.0.1:47470`.
- **Wi-Fi Mode:** Uses `mdns-sd` to discover `_feathercam._tcp.local.` devices on the LAN, plus supports direct `IP:port` entry.
- **Anti-Latency Frame Dropper:** Uses a bounded channel (capacity 3 frames) between socket reader and decoder. If full, drops queued `0x03` delta frames and waits for the next `0x02` IDR frame (sending `request_keyframe` if drops persist > 300 ms).

#### `decoder` Module (`trait FrameDecoder`)
- Interface: accepts raw H.264 Annex-B bytes (`push_nal`) and produces owned BGRA/RGBA frame buffers (`width`, `height`, `pixels`).
- **`FfmpegDecoder`:** Spawns `ffmpeg` with:
  ```text
  ffmpeg -hide_banner -loglevel error \
    -fflags nobuffer+flush_packets -flags low_delay \
    -probesize 32 -analyzeduration 0 \
    -hwaccel d3d11va -f h264 -i pipe:0 \
    -f rawvideo -pix_fmt rgba pipe:1
  ```
- Automatically retries without `-hwaccel d3d11va` if hardware decode fails on initialization, updating UI telemetry with active decoder mode (`D3D11VA` vs `CPU`).
- Re-initializes cleanly when incoming resolution changes (detected via `capabilities` or format acknowledgment).

#### `vcam` Module (`trait VirtualCameraSink`)
- Interface: `send_frame(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<()>`.
- **`UnityCaptureSink`:** Opens/creates UnityCapture's Windows Named Shared Memory (`UnityCapture_Mutx0` / `UnityCapture_Data0`) via `windows-sys` and writes RGBA pixels in UnityCapture's expected header + bottom-up/top-down format (with configurable horizontal mirror, vertical flip, and 90°/180°/270° rotation applied in one fast pass).
- **Standby Card Generator:** When no phone is connected or while reconnecting, a lightweight 30fps timer pushes a clean dark slate frame (`FeatherCam — Waiting for Phone` or `Reconnecting...`) to `UnityCaptureSink` so OBS, Artcraft, Zoom, and Chrome never lose the video device.

#### `ui` Module (`egui` / `eframe` + `tray-icon`)
- Single lightweight native window (~420×640 default, resizable):
  - Top bar: Connection mode (`USB` / `Wi-Fi`), discovered device dropdown / IP field, `Connect / Disconnect` button.
  - Center: Hardware-accelerated live camera preview (updates from latest-frame atomic slot; skips texture upload when minimized to tray for near-zero GPU/CPU cost).
  - Controls panel: Lens selector (`Front`, `Back Wide`, `Ultrawide`, etc.), Preset (`1080p30`, `1080p60`, `720p30`, `720p60`), Bitrate slider (`2–12 Mbps`), Mirror H / Flip V / Rotate 90°, Focus Lock, Exposure Lock, Exposure EV slider, Zoom slider, Torch toggle, Phone Blackout toggle.
  - Footer telemetry: Active transport, actual FPS, estimated latency (ms), bitrate (Mbps), decoder mode (`D3D11VA`/`CPU`), phone battery %.
- **System Tray:** Closing/minimizing to tray keeps the virtual webcam running silently in the background; tray menu offers `Show Window`, `Switch Front/Back`, `Toggle Blackout`, and `Quit`.

---

## 5. Error Handling & Edge Cases

| Failure Scenario | Expected Behavior |
| :--- | :--- |
| USB cable unplugged mid-recording | `VirtualCameraSink` switches to `Reconnecting...` standby frame at 30fps; `transport` polls `adb devices` every 1s, re-runs `adb forward` on replug, reconnects, and requests IDR keyframe automatically. |
| Wi-Fi packet loss / bandwidth dip | Bounded frame queue drops stale delta frames until next IDR; heartbeat detects dead peer within 3s and triggers auto-reconnect. |
| `UnityCapture` filter not registered | Startup check detects missing COM CLSID in Windows Registry and displays a clear banner pointing to `driver\install.ps1` (with one-click copy command). |
| `adb` or `ffmpeg` missing from `PATH` | Startup check reports exact missing binary (`scoop install adb` / `scoop install ffmpeg`); Wi-Fi mode remains usable even without `adb`. |
| GPU doesn't support `d3d11va` H.264 decode | `FfmpegDecoder` detects early exit on startup and transparently falls back to low-latency CPU H.264 decode. |
| Lens switch or resolution change mid-recording | Phone flushes encoder and emits fresh SPS/PPS + IDR; desktop restarts FFmpeg decoder (<150ms) and preserves virtual camera output without dropping downstream apps. |
| Chrome/Edge doesn't show webcam right after driver install | `driver/install.ps1` prints a reminder to restart open browsers once after initial DirectShow registration. |
| Phone portrait orientation vs landscape mount | Phone encodes native landscape sensor frames; desktop applies user-selected 90°/180°/270° rotation + mirror before pushing to virtual cam. |

---

## 6. Build Tooling & Driver Setup (Windows 10)

All tooling stays lightweight via Scoop (no Visual Studio IDE, no Android Studio IDE):

1. **Rust (GNU toolchain, ~200 MB):**
   - `scoop install mingw`
   - Install `rustup` with default host `x86_64-pc-windows-gnu`.
   - Project `.cargo/config.toml` sets `linker` and `ar` to Scoop's MinGW binaries so `eframe`/`egui` links Windows system libs (`shlwapi`, etc.) cleanly.
2. **Android CLI Build (~500 MB):**
   - `scoop install adb openjdk`
   - Android `cmdline-tools` + `platform-tools` + `build-tools;34.0.0` + `platforms;android-34` via `sdkmanager`.
   - Build & sideload via `.\gradlew.bat assembleDebug` + `adb install -r app\build\outputs\apk\debug\app-debug.apk`.
3. **Virtual Webcam Driver (~300 KB):**
   - `driver\install.ps1` (run once as Administrator) fetches/places prebuilt MIT-licensed `UnityCaptureFilter64.dll` and registers it with `regsvr32`.

---

## 7. Testing & Verification Strategy

1. **Rust Unit Tests (`cargo test`):**
   - Binary framing encode/decode round-trip, fragmented TCP reads, invalid length rejection (>4 MiB), JSON control serde tests.
   - Frame transform tests (mirror, flip, 90°/180°/270° rotation dimensions & pixel positions).
   - `UnityCapture` shared-memory header packing layout verification.
2. **No-Phone Desktop Loopback Test (`tools/mock_sender.ps1`):**
   - Generates live 1080p30 H.264 video (`ffmpeg -f lavfi -i testsrc2`) wrapped in FeatherCam's 9-byte protocol over localhost TCP.
   - Verifies end-to-end Rust decode, `egui` live preview, latency/FPS telemetry, and live DirectShow output in Chrome/OBS without needing the phone connected.
3. **Android Build & Device Smoke Test:**
   - `./gradlew assembleDebug` succeeds cleanly with zero warnings/errors.
   - On physical Android device: verify camera permissions, foreground service persistence, front/back/ultrawide switching, AF/AE lock, zoom, torch, and Blackout Mode.
4. **End-to-End Windows 10 Acceptance Check:**
   - Verify **Unity Video Capture** (FeatherCam feed) works cleanly in Chrome (`webcamtests.com`) and recording software (Artcraft / OBS) at 1080p30 & 1080p60 over both USB and Wi-Fi.
   - Verify zero watermark, idle desktop RAM ~15–35 MB, glass-to-webcam latency visually snappy (<80ms on USB), and clean auto-reconnect after unplugging/replugging the USB cable mid-stream.
