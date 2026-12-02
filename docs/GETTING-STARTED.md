# Getting Started with FeatherCam

This step-by-step guide walks through installing FeatherCam on Windows and Android, connecting over Wi-Fi or USB, configuring OBS / Zoom / browsers, and fixing common issues.

---

## 1. One-Time Windows Setup

### Install `ffmpeg` (Required)
FeatherCam uses `ffmpeg` for hardware-accelerated H.264 decoding (D3D11VA, with automatic CPU fallback).

Using [Scoop](https://scoop.sh/):
```powershell
scoop install ffmpeg
```
Or using `winget`:
```powershell
winget install Gyan.FFmpeg
```
Verify it is available by opening a fresh terminal and running `ffmpeg -version`.

### Install `adb` (Optional — for USB Cable Mode)
If you plan to connect over a USB cable (lowest latency + keeps your phone charged), install Android Platform Tools (`adb`):
```powershell
scoop install adb
```
*(You can skip `adb` if you only plan to use Wi-Fi.)*

### Register the Virtual Webcam Driver
FeatherCam outputs video through the open-source `UnityCaptureFilter64.dll` DirectShow filter so every Windows app sees it as a standard camera (**Unity Video Capture**).

1. Right-click the Start button and open **Windows PowerShell (Admin)** or **Terminal (Admin)**.
2. Run:
   ```powershell
   powershell -ExecutionPolicy Bypass -File "path\to\FeatherCam\driver\install.ps1"
   ```
3. You should see confirmation that the x64 filter CLSID `{5C2CD55C-92AD-4999-8666-912BD3E70010}` is registered.
4. **Important:** If Chrome, Edge, Discord, or OBS were already running, restart them once so they pick up the newly registered webcam.

To unregister the virtual webcam at any time, run `driver\uninstall.ps1` in an Administrator PowerShell window.

---

## 2. Install FeatherCam on Android

FeatherCam requires **Android 8.0 (API 26)** or newer.

### Option A: Sideload over USB (`adb`)
```powershell
adb install -r path\to\FeatherCam.apk
```

### Option B: Install directly on your phone
1. Copy `FeatherCam.apk` to your phone (via USB file transfer, Google Drive, or local download).
2. Tap the `.apk` file in your phone's Files app.
3. If prompted, enable **Install unknown apps** for that app and tap **Install**. *(If Google Play Protect mentions an unrecognized developer because the APK is self-built, tap **More details → Install anyway**.)*
4. Open **FeatherCam** and tap **Start camera**, then grant **Camera** permission (and **Notifications** on Android 13+ so the foreground streaming status appears cleanly).

---

## 3. Connect Over Wi-Fi

Best for quick setups when your phone and PC are on the same local Wi-Fi network.

1. On your phone, open **FeatherCam** and tap **Start camera**.
2. Notice the **Wi-Fi address** shown near the bottom (for example `192.168.1.4:47470`).
3. On Windows, open **FeatherCam** (`feathercam.exe`).
4. Select **Wi-Fi** in the top toggle:
   - Your phone should appear automatically in the device dropdown via mDNS (`_feathercam._tcp`), **or**
   - Type the `IP:47470` shown on your phone into the address box.
5. Click **Connect**.

---

## 4. Connect Over USB Cable (Recommended for Long Recordings)

USB mode routes traffic over `adb forward` (`127.0.0.1:47470`), eliminating Wi-Fi interference while charging your phone at the same time.

### Enable USB Debugging on Android (One-Time)
1. Open Android **Settings → About phone**.
2. Tap **Build number** (or **OS version / MIUI version** on Xiaomi/POCO/Redmi) **7 times** until you see *"You are now a developer"*.
3. Go to **Settings → System → Developer options** (or **Additional settings → Developer options**).
4. Turn on **USB debugging**.
5. Plug your phone into your Windows PC with a data-capable USB cable and tap **Allow** on the *"Allow USB debugging?"* prompt (check *Always allow from this computer*).

### Start USB Streaming
1. Open **FeatherCam** on your phone and tap **Start camera**.
2. Open **FeatherCam** on Windows, select **USB**, and pick your device (click **Refresh** if you just plugged it in).
3. Click **Connect** — FeatherCam runs `adb forward` automatically and begins streaming.

---

## 5. Use FeatherCam in OBS, Zoom, Discord, and Browsers

Once FeatherCam is running on Windows, **Unity Video Capture** is immediately available across Windows apps — even before your phone connects (it outputs a clean dark standby card so apps never crash or lose the camera handle).

- **OBS Studio:** Sources → `+` → **Video Capture Device** → choose **Unity Video Capture**.
- **Zoom / Discord / Teams:** Settings → Video → Camera → **Unity Video Capture**.
- **Chrome / Edge:** Visit `webcamtests.com` or any web meeting app and choose **Unity Video Capture**.

### Framing & Thermal Tips
- **Phone mounted vertically vs. horizontally:** Mount your phone horizontally for native 16:9 widescreen, or mount vertically and use **Rotate 90°** + **Mirror H** right inside the desktop **Framing** bar.
- **Prevent phone overheating during long sessions:** Once your shot is framed, toggle **Phone blackout** (from either Windows or your phone). The phone display turns pure `#000000`, dims backlight to 1%, and detaches the local preview surface while the H.264 stream keeps running. Double-tap the phone screen anytime to wake it.
- **Keep desktop CPU/GPU near zero while recording:** Click the close (`×`) button on the Windows FeatherCam window to minimize it to the **System Tray**. Texture preview uploads pause automatically while the virtual webcam keeps feeding OBS/Zoom at full frame rate. Right-click the tray icon to show the window, flip front/back camera, toggle blackout, or quit.

---

## 6. Troubleshooting

| Symptom | Cause & Fix |
| :--- | :--- |
| **"Unity Video Capture" does not appear in Chrome/Edge/OBS** | Run `driver\install.ps1` as **Administrator**, then restart open browsers or OBS once. |
| **Desktop banner says `ffmpeg` not found** | Install `ffmpeg` (`scoop install ffmpeg`) and restart FeatherCam so it picks up the updated `PATH`. |
| **USB device list is empty** | Verify `adb devices` shows your phone as `device` (not `unauthorized`). Unlock your phone and accept the USB debugging dialog, and make sure you are using a data cable (not charge-only). |
| **Wi-Fi cannot connect** | Confirm both phone and laptop are on the same Wi-Fi network (not Guest isolation), and allow `feathercam.exe` through Windows Defender Firewall for Private networks. |
| **Image is sideways or mirrored** | Use **Rotate 90°**, **Mirror H**, or **Flip V** in the desktop **Framing** controls. |
| **High latency on Wi-Fi** | Lower bitrate from `8–12 Mbps` to `4–6 Mbps`, switch to 5 GHz Wi-Fi, or switch to **USB** mode. |
| **Cable bumped mid-recording** | Leave OBS/Zoom open — FeatherCam holds the webcam alive with a `Reconnecting...` card and resumes automatically within ~1–2 seconds of replugging. |
