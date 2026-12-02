<p align="center">
  <img src="assets/logo/feathercam-icon.png" alt="FeatherCam logo" width="112" height="112" />
</p>

<h1 align="center">FeatherCam</h1>

<p align="center">
  Lightweight, HD, watermark-free Android-to-Windows virtual webcam over USB or Wi-Fi.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-c94a00.svg" alt="License: Apache 2.0" /></a>
  <img src="https://img.shields.io/badge/windows-10%20%2F%2011%20(x64)-171717.svg" alt="Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/android-8.0%2B%20(API%2026%2B)-171717.svg" alt="Android 8.0+" />
</p>

---

FeatherCam turns an Android phone into a standard DirectShow webcam on Windows 10 and 11 (visible in OBS Studio, Zoom, Discord, Chrome, Edge, and any app that reads a webcam). It avoids Electron bloat, watermarks, subscription paywalls, and oversized mobile SDKs.

## Highlights

- **Small footprint:** Native Rust desktop app (`egui`/`eframe`, single executable) paired with a pure Kotlin Android APK under **1 MB** using Android's built-in `Camera2` and `MediaCodec` APIs directly.
- **True HD, zero watermark:** Hardware H.264 encoding on Android (`1080p` or `720p`, `30` or `60 fps`, `2–12 Mbps`) and `ffmpeg` D3D11VA hardware decoding on Windows with automatic CPU fallback.
- **USB cable or Wi-Fi:** Use USB (`adb forward`, zero Wi-Fi jitter while charging your phone) or local Wi-Fi (`_feathercam._tcp` mDNS auto-discovery, manual IP, or QR code) over one shared 9-byte framed TCP protocol.
- **Remote camera controls from Windows:** Switch between front, back wide, ultrawide, and telephoto lenses; lock focus (AF) and exposure (AE); adjust EV bias, optical/digital zoom, torch, mirror, flip, and 90°/180°/270° rotation.
- **AMOLED Blackout Mode:** One click (from either the phone or Windows) switches the phone screen to `#000000`, drops backlight to 1%, and detaches the local preview surface to prevent overheating during long recordings.
- **Recording-safe reconnect:** Unplugging the cable or hitting a Wi-Fi blip switches the virtual camera smoothly to a 30 fps standby card and reconnects automatically without crashing or dropping the webcam in OBS or Zoom.
- **System tray background mode:** Close the desktop window to hide it to the Windows tray while streaming continues with zero UI texture overhead.

## Quick Start (5 Minutes)

> Need a full walkthrough with USB Debugging steps, OBS/Zoom tips, and troubleshooting? Read **[docs/GETTING-STARTED.md](docs/GETTING-STARTED.md)**.

### 1. Prerequisites on Windows
- **`ffmpeg`** in `PATH` (for hardware/CPU H.264 decode):
  ```powershell
  scoop install ffmpeg
  ```
- **`adb`** in `PATH` *(optional, only needed for USB cable mode)*:
  ```powershell
  scoop install adb
  ```

### 2. Register the Virtual Webcam Driver (One-Time)
Open **PowerShell as Administrator** inside the FeatherCam folder and run:
```powershell
powershell -ExecutionPolicy Bypass -File .\driver\install.ps1
```
This downloads and verifies the MIT-licensed 64-bit `UnityCaptureFilter64.dll` and registers **Unity Video Capture** as a DirectShow webcam. Restart Chrome or Edge once if they were already open.

*(To remove the driver cleanly later, run `.\driver\uninstall.ps1` as Administrator.)*

### 3. Install the Android App
Download or build `app-debug.apk` (under 1 MB) and install it on your Android 8.0+ phone:
```powershell
adb install -r .\android\app\build\outputs\apk\debug\app-debug.apk
```
*(Or transfer the APK to your phone and tap it to install.)*

### 4. Connect and Stream
1. Open **FeatherCam** on your phone and tap **Start camera**.
2. Launch **FeatherCam** on Windows (`feathercam.exe`).
3. Choose **USB** (with USB Debugging enabled) or **Wi-Fi** (pick your phone from the discovered list or enter its `IP:47470`), then click **Connect**.
4. In OBS Studio, Zoom, Discord, or Chrome (`webcamtests.com`), select **Unity Video Capture**.

## Architecture

```text
[Android Phone — Native Kotlin APK (< 1 MB)]
  Camera2 (Front / Back Wide / Ultrawide / Telephoto)
     │  zero-copy GPU Surface
     ▼
  MediaCodec Hardware H.264 Encoder (low-latency, no B-frames)
     │
     ▼  9-Byte Framed Binary + JSON Control Stream (TCP port 47470)
     ├── USB:   desktop auto-runs `adb forward tcp:47470 tcp:47470`
     └── Wi-Fi: mDNS (`_feathercam._tcp`) discovery or direct IP:port
     │
     ▼
[Windows 10/11 — Native Rust Desktop App]
  Transport Manager (auto-reconnect, heartbeat, anti-latency frame dropper)
     │
     ▼
  FfmpegDecoder (D3D11VA hardware H.264 decode, automatic CPU fallback)
     │
     ├──► UnityCaptureSink (Named Shared Memory → DirectShow Virtual Webcam)
     └──► egui / eframe Studio UI + Windows System Tray
```

### Repository Structure

| Path | Description |
| :--- | :--- |
| `desktop/` | Rust desktop app (`protocol`, `decoder`, `vcam`, `transport`, `ui` + system tray) |
| `android/` | Minimal native Kotlin Gradle project (`Camera2`, `MediaCodec`, `StreamService`, `MainActivity`) |
| `driver/` | PowerShell install/uninstall scripts for `UnityCaptureFilter64.dll` |
| `tools/` | `mock_sender.ps1` — local `ffmpeg` H.264 test sender for testing desktop without a phone |
| `assets/logo/` | Master PNG and multi-size Windows ICO brand icons |
| `docs/` | User tutorial ([GETTING-STARTED.md](docs/GETTING-STARTED.md)) and design specification |
| `PRODUCT.md` / `DESIGN.md` | UI/UX strategy and visual design tokens ("The Warm Studio Monitor") |

## Building from Source

FeatherCam uses a lightweight CLI toolchain on Windows (no Visual Studio or Android Studio required).

### Desktop (`desktop/`)
```powershell
scoop install mingw rustup-gnu ffmpeg adb
rustup default stable-x86_64-pc-windows-gnu

cd desktop
cargo test
cargo build --release
# Output: desktop\target\release\feathercam.exe
```

### Test Desktop Without a Phone
Start the local H.264 test stream in one terminal:
```powershell
powershell -ExecutionPolicy Bypass -File .\tools\mock_sender.ps1
```
Then run `feathercam.exe`, switch to **Wi-Fi**, enter `127.0.0.1:47470`, and click **Connect**.

### Android (`android/`)
```powershell
scoop bucket add java
scoop install temurin17-jdk android-clt
sdkmanager "platform-tools" "build-tools;34.0.0" "platforms;android-34"

cd android
.\gradlew.bat testDebugUnitTest lintDebug assembleDebug
# Output: android\app\build\outputs\apk\debug\app-debug.apk
```

## Contributing

Contributions, bug reports, and device compatibility notes are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup, test commands, and UI guidelines.

## Acknowledgments & License

- Virtual DirectShow camera bridge powered by [UnityCapture](https://github.com/schellingb/UnityCapture) (MIT License, by Bernhard Schelling).
- FeatherCam is licensed under the **[Apache License 2.0](LICENSE)**.
