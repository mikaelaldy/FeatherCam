# Contributing to FeatherCam

Thanks for taking the time to contribute to FeatherCam. Every bug report, device compatibility fix, protocol improvement, and UI polish PR helps keep this tool small, fast, and dependable.

## Development Setup

FeatherCam is designed to build cleanly with lightweight CLI tools (no Visual Studio or Android Studio required).

### Windows Desktop (`desktop/`)
- Rust (`stable-x86_64-pc-windows-gnu`) + MinGW (`gcc`, `ar`, `windres`)
- `ffmpeg` and `adb` on `PATH`

```powershell
scoop install mingw rustup-gnu ffmpeg adb
rustup default stable-x86_64-pc-windows-gnu
```

Run checks from `desktop/`:
```powershell
cargo fmt -- --check
cargo test
cargo build --release
```

### Testing Desktop Without an Android Phone
Use the built-in loopback test sender to stream live H.264 video (`ffmpeg testsrc2`) wrapped in FeatherCam's 9-byte protocol over localhost:
```powershell
powershell -ExecutionPolicy Bypass -File .\tools\mock_sender.ps1
```
Then launch `feathercam.exe`, pick **Wi-Fi**, enter `127.0.0.1:47470`, and click **Connect**.

For portrait decoder coverage, start the mock with `-Width 720 -Height 1280 -Fps 30`. To exercise the phone orientation hint and a network interruption, start a landscape mock with `-Width 1280 -Height 720 -OutputRotation 90 -DisconnectAfterSeconds 8`, then choose **Auto** in the desktop inspector. Change the format preset during a separate run to exercise decoder reconfiguration.

Use the same Windows preset and DirectShow size when comparing runs. Check preview dimensions, proportions, standby frames, and reconnect before testing native portrait with a consumer that can request an exact custom size.

### Android Companion App (`android/`)
- JDK 17 (`temurin17-jdk` or equivalent)
- Android SDK 34 (`platform-tools`, `build-tools;34.0.0`, `platforms;android-34`)

Run checks from `android/`:
```powershell
.\gradlew.bat testDebugUnitTest lintDebug assembleDebug
```

## Design & Code Standards

- **Keep it light:** Avoid adding heavy third-party mobile SDKs (CameraX, Jetpack Compose, Material bloat) or Electron/browser runtimes. Keep the Android APK small and desktop RAM low.
- **UI consistency:** All desktop (`egui`) and Android UI changes should follow [PRODUCT.md](PRODUCT.md) and [DESIGN.md](DESIGN.md) ("The Warm Studio Monitor" palette, sentence-case labels, zero decorative overlay badges or nested card cages).
- **Protocol stability:** Any change to the 9-byte binary frame envelope or JSON control schema (`0x04`) must be updated and unit-tested in both `desktop/src/protocol/` and `android/app/src/main/java/com/feathercam/Protocol.kt`.
- **Clean commits & PRs:** Include what changed, why, and how you verified it (test output, device model/Android version if testing hardware encoders or Camera2 quirks).

## License

By contributing to FeatherCam, you agree that your contributions will be licensed under the [Apache License 2.0](LICENSE).
