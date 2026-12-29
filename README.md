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

FeatherCam turns an Android phone into a DirectShow webcam on Windows 10 and 11. Choose **FeatherCam** as your camera in OBS Studio, Zoom, Discord, Chrome, or Edge.

![FeatherCam Windows studio displaying a 720 by 1280 portrait test feed](docs/screenshots/windows-portrait.png)

The image shows a running Windows build connected to the local mock sender. See [before and after screenshots and test results](docs/VALIDATION.md).

## What's new in v0.4.1

- The Android app now checks GitHub Releases on launch. When an update exists, an **Update vX.Y.Z** button appears in the top bar and opens the release page. **Settings → Check for updates** runs the check on demand and shows whether FeatherCam is up to date.
- Stream the phone microphone over the same USB or Wi-Fi connection. Choose the Windows output under **Play through**; route it through a virtual audio cable such as VB-CABLE to use the phone as a microphone in OBS, Zoom, or Discord.
- Follow a live **USB setup** checklist with progress. Each step checks itself off, and **Install ADB** or **Install driver** handles missing tools without Scoop or other package managers.

## Highlights

- **Small footprint:** Native Rust desktop app and an R8-minified Kotlin Android APK that uses `Camera2` and `MediaCodec`.
- **HD video without a watermark:** Hardware H.264 encoding on Android at `1080p` or `720p`, `30` or `60 fps`, and `2–12 Mbps`.
- **USB cable or Wi-Fi:** Use USB (`adb forward`, zero Wi-Fi jitter while charging your phone) or local Wi-Fi (`_feathercam._tcp` mDNS auto-discovery, manual IP, or QR code) over one shared 9-byte framed TCP protocol.
- **Remote camera controls from Windows:** Switch between front, back wide, ultrawide, and telephoto lenses; lock focus (AF) and exposure (AE); adjust EV bias, optical/digital zoom, torch, mirror, flip, and 90°/180°/270° rotation.
- **AMOLED Blackout Mode:** One click (from either the phone or Windows) switches the phone screen to `#000000`, drops backlight to 1%, and detaches the local preview surface to prevent overheating during long recordings.
- **Recording-safe reconnect:** Unplugging the cable or hitting a Wi-Fi blip switches the virtual camera smoothly to a 30 fps standby card and reconnects automatically without crashing or dropping the webcam in OBS or Zoom.
- **Portrait framing:** Rotate the Windows preview and webcam together. The default webcam mode fits portrait into a landscape frame. Matching custom DirectShow formats can use portrait passthrough. See [portrait setup](docs/GETTING-STARTED.md#record-a-portrait-shot).
- **System tray background mode:** Close the desktop window to hide it to the Windows tray while streaming continues with zero UI texture overhead.
- **Phone microphone on the same cable:** Turn on **Phone mic** and pick a Windows output under **Play through**. Choose a virtual audio cable such as VB-CABLE's `CABLE Input` to use the phone as a microphone in OBS, Zoom, or Discord. A live level bar shows the incoming sound.
- **Guided USB setup:** The setup guide shows a live checklist with progress: install ADB, register the webcam driver, install a decoder, authorize the phone, start the phone camera, and pick FeatherCam in your app. Each step checks itself off as FeatherCam verifies it. **Install ADB** and **Install driver** download and set up what is missing without needing Scoop, winget, or Android Studio.

## Quick Start (5 Minutes)

> Need a full walkthrough with USB Debugging steps, OBS/Zoom tips, and troubleshooting? Read **[docs/GETTING-STARTED.md](docs/GETTING-STARTED.md)**.

### 1. Install FeatherCam on Windows

Download **`FeatherCam-Setup-x64.exe` (1-click installer)** and run it. With the default options, Setup installs FeatherCam, adds it to the Start menu, and registers the **FeatherCam** virtual webcam offline. [GitHub Releases](https://github.com/mikaelaldy/FeatherCam/releases)

For the portable option, download **`FeatherCam-windows-x64-portable.zip`** from the same release and extract it. Open `feathercam.exe`, click **Install driver**, and approve the Windows prompt.

Reopen any video apps that were running when you registered the webcam. If Windows lacks Media Foundation, install the fallback with `scoop install ffmpeg`.

### 2. Install the Android App

Download `FeatherCam-android.apk` from [GitHub Releases](https://github.com/mikaelaldy/FeatherCam/releases). Transfer the R8-minified release APK to your Android 8.0+ phone and tap it to install, or use `adb` with USB debugging enabled.

```powershell
adb install -r .\FeatherCam-android.apk
```

### 3. Connect and Stream
1. Open **FeatherCam** on your phone and tap **Start camera**.
2. Launch **FeatherCam** on Windows (`feathercam.exe`).
3. Select a connection mode, then click **Connect**.
   - **USB** requires Android Platform Tools (`adb`) on the PC. Click **Install ADB** in FeatherCam or run `winget install --id Google.PlatformTools -e` (Scoop: `scoop install adb`). On the phone, enable **USB debugging** in **Developer options**, connect with a data-capable USB cable, and tap **Allow** on the *“Allow USB debugging?”* prompt. Select your phone in FeatherCam. The **USB setup** checklist in the inspector and Setup guide tracks each step and shows what is still missing.
   - **Wi-Fi** requires neither USB debugging nor `adb`. Put both devices on the same local network, then select your phone or enter its `IP:47470`.
4. In OBS Studio, Zoom, Discord, or your browser, select **FeatherCam**.
5. Optional: for phone audio, open **FeatherCam → Setup guide → Webcam & tips**, turn on **Phone mic**, and route it through a virtual audio cable. See [phone microphone](docs/GETTING-STARTED.md#use-the-phone-as-a-microphone).

For USB mode, FeatherCam automatically checks `PATH`, `%ANDROID_HOME%\platform-tools`, `%ANDROID_SDK_ROOT%\platform-tools`, `%LOCALAPPDATA%\Android\Sdk\platform-tools`, `%LOCALAPPDATA%\FeatherCam\platform-tools` (used by **Install ADB**), and the `apps\adb\current\platform-tools` and `apps\android-clt\current\platform-tools` folders under `%USERPROFILE%\scoop` or `%SCOOP%`.

## Architecture

```text
[Android Phone — R8-Minified Kotlin APK]
  Camera2 (Front / Back Wide / Ultrawide / Telephoto)
     │  zero-copy GPU Surface
     ▼
  MediaCodec Hardware H.264 Encoder (low-latency, no B-frames)
     │
     ▼  9-Byte Framed Binary + JSON Control Stream (TCP port 47470)
     ├── USB:   adb forward from a temporary Windows port to phone port 47470
     └── Wi-Fi: mDNS (`_feathercam._tcp`) discovery or direct IP:port
     │   also: PCM s16le 48 kHz mono microphone frames (msg type 0x06)
     ▼
[Windows 10/11 — Native Rust Desktop App]
  Transport Manager (auto-reconnect, heartbeat, anti-latency frame dropper)
     │
     ├──► H.264 Decoder (Media Foundation hardware decoding, FFmpeg fallback)
     │       │
     │       └──► UnityCaptureSink (Named Shared Memory → FeatherCam DirectShow Webcam)
     ├──► Audio output (chosen Windows device, e.g. virtual cable input)
     └──► egui / eframe Studio UI + Windows System Tray
```

For USB, FeatherCam asks ADB to assign an ephemeral local port (`tcp:0`) and forwards it to `tcp:47470` on the phone. If an older ADB client rejects automatic port assignment, FeatherCam tries local port `47470`.

### Repository Structure

| Path | Description |
| :--- | :--- |
| `desktop/` | Rust desktop app (`protocol`, `decoder`, `vcam`, `transport`, `ui` + system tray) |
| `android/` | Minimal native Kotlin Gradle project (`Camera2`, `MediaCodec`, `StreamService`, `MainActivity`) |
| `driver/` | PowerShell install/uninstall scripts for `UnityCaptureFilter64.dll` |
| `installer/` | Inno Setup script and [local build instructions](installer/README.md) |
| `tools/` | `mock_sender.ps1` — local `ffmpeg` H.264 test sender for testing desktop without a phone |
| `assets/logo/` | Master PNG and multi-size Windows ICO brand icons |
| `docs/` | User tutorial ([GETTING-STARTED.md](docs/GETTING-STARTED.md)) and design specification |
| `PRODUCT.md` / `DESIGN.md` | UI/UX strategy and visual design tokens ("The Warm Studio Monitor") |

## Building from Source

FeatherCam uses a lightweight CLI toolchain on Windows (no Visual Studio or Android Studio required).

### Desktop (`desktop/`)
```powershell
scoop install mingw rustup-gnu ffmpeg adb # FFmpeg is used by decoder tests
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
Then run `feathercam.exe`, switch to **Wi-Fi**, enter `127.0.0.1:47470`, and click **Connect**. Start the mock with `-Width 720 -Height 1280` for a portrait H.264 source, `-OutputRotation 90` to exercise Auto rotation on a landscape source, or `-DisconnectAfterSeconds 8` for a one-time connection drop. Use the Windows format controls to test a format change during streaming.

### Android (`android/`)
```powershell
scoop bucket add java
scoop install temurin17-jdk android-clt
sdkmanager "platform-tools" "build-tools;34.0.0" "platforms;android-34"

cd android
.\gradlew.bat --no-daemon testDebugUnitTest lintDebug assembleRelease
# Output: app\build\outputs\apk\release\app-release.apk
```

The build uses your local debug key unless you supply all four signing variables (`FEATHERCAM_KEYSTORE_PATH`, `FEATHERCAM_KEYSTORE_PASSWORD`, `FEATHERCAM_KEY_ALIAS`, and `FEATHERCAM_KEY_PASSWORD`). For GitHub Actions, store the base64-encoded keystore as `FEATHERCAM_KEYSTORE_BASE64` and add the other three values as secrets. Use the same signing key across releases so users can update in place. A fresh runner can generate a different debug key on each build.

## Contributing

Contributions, bug reports, and device compatibility notes are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup, test commands, and UI guidelines.

## Acknowledgments & License

- Virtual DirectShow camera bridge powered by [UnityCapture](https://github.com/schellingb/UnityCapture) (MIT License, by Bernhard Schelling).
- FeatherCam is licensed under the **[Apache License 2.0](LICENSE)**.
