# Getting Started with FeatherCam

This guide covers FeatherCam v0.4.1 on Windows 10 or 11 and Android 8.0 or later.

---

## 1. One-Time Windows Setup

Download **`FeatherCam-Setup-x64.exe` (1-click installer)**, run it, and approve the Windows prompt. With the default options, Setup installs FeatherCam, adds it to the Start menu, and registers the **FeatherCam** virtual webcam offline. [GitHub Releases](https://github.com/mikaelaldy/FeatherCam/releases)

For the portable option, download **`FeatherCam-windows-x64-portable.zip`** from the same release and extract it. Open `feathercam.exe`, click **Install driver**, and approve the Windows prompt.

Reopen OBS, Zoom, Discord, or your browser if it was open when the webcam was registered.

### FFmpeg fallback

FeatherCam uses Windows Media Foundation for hardware H.264 decoding on standard Windows 10 and 11. If Media Foundation is unavailable, FeatherCam automatically tries FFmpeg. On stripped Windows LTSC and N installations that lack media components, install `ffmpeg` on your `PATH`, then restart FeatherCam. The setup checklist shows this step only when Media Foundation is missing.

With `winget` (built into Windows 10 and 11):
```powershell
winget install Gyan.FFmpeg
```
With [Scoop](https://scoop.sh/) if you already use it:
```powershell
scoop install ffmpeg
```
Or download a Windows build from [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) and add its `bin` folder to `PATH`. Verify with `ffmpeg -version` in a fresh terminal.

### Install `adb` for USB mode

You do not need Scoop, winget, or Android Studio. Pick whichever fits your PC:

- **FeatherCam downloads it for you:** click **Install ADB** in the setup checklist or the USB banner. FeatherCam downloads Google’s official Platform Tools into `%LOCALAPPDATA%\FeatherCam\platform-tools` and uses it right away. To remove it later, delete that folder.
- **winget:** `winget install --id Google.PlatformTools -e`
- **Scoop:** `scoop install adb`
- **Android SDK or manual download:** install Platform Tools from Google and add its folder to `PATH`.

FeatherCam automatically looks for `adb.exe` in these locations:

- `PATH`
- `%ANDROID_HOME%\platform-tools` or `%ANDROID_SDK_ROOT%\platform-tools`
- `%LOCALAPPDATA%\Android\Sdk\platform-tools`
- `%LOCALAPPDATA%\FeatherCam\platform-tools` (the **Install ADB** folder)
- Scoop’s `apps\adb\current\platform-tools` and `apps\android-clt\current\platform-tools` folders under `%USERPROFILE%\scoop` or `%SCOOP%`

### Manage the virtual webcam driver manually

If you skipped driver registration in Setup, click **Install driver** in FeatherCam or run this command from an Administrator PowerShell in the FeatherCam folder.

```powershell
powershell -ExecutionPolicy Bypass -File .\driver\install.ps1
```

Uninstall FeatherCam from Windows Settings to remove the app and its webcam registration. For the portable version, run `driver\uninstall.ps1` as Administrator before deleting the extracted folder.

---

## 2. Install FeatherCam on Android

Download `FeatherCam-android.apk` from [GitHub Releases](https://github.com/mikaelaldy/FeatherCam/releases). The R8-minified release APK requires **Android 8.0 (API 26)** or newer.

### Option A: Sideload over USB (`adb`)
```powershell
adb install -r .\FeatherCam-android.apk
```

### Option B: Install directly on your phone
1. Download the APK on your phone or transfer it from your PC.
2. Open `FeatherCam-android.apk` in the Files app.
3. If prompted, enable **Install unknown apps** for Files and tap **Install**.

Open **FeatherCam**, tap **Start camera**, and grant **Camera** permission. On Android 13 or later, allow notifications to see the streaming status.

If Android rejects an update because it was signed with a different key, uninstall the old build before installing the release APK.

---

## 3. Connect Over Wi-Fi

Connect your phone and PC to the same local Wi-Fi network. Wi-Fi mode requires neither USB debugging nor `adb`.

1. On your phone, open **FeatherCam** and tap **Start camera**.
2. Notice the **Wi-Fi address** shown near the bottom (for example `192.168.1.4:47470`).
3. On Windows, open **FeatherCam** (`feathercam.exe`).
4. Select **Wi-Fi** in the top toggle:
   - Your phone should appear automatically in the device dropdown via mDNS (`_feathercam._tcp`), **or**
   - Type the `IP:47470` shown on your phone into the address box.
5. Click **Connect**.

---

## 4. Connect Over USB Cable (Recommended for Long Recordings)

USB mode requires [Android Platform Tools (`adb`) on Windows](#install-adb-for-usb-mode), USB debugging on your phone, and a data-capable USB cable. FeatherCam runs `adb forward` to route traffic from an ephemeral port on the PC’s loopback address (`127.0.0.1`) to TCP port `47470` on the phone. If an older ADB client rejects automatic port assignment, FeatherCam tries local port `47470`.

### Enable USB Debugging on Android (One-Time)
1. Open Android **Settings → About phone**.
2. Tap **Build number** (or **OS version / MIUI version** on Xiaomi/POCO/Redmi) **7 times** until you see *"You are now a developer"*.
3. Go to **Settings → System → Developer options** (or **Additional settings → Developer options**).
4. Turn on **USB debugging**.
5. Plug your phone into your Windows PC with a data-capable USB cable and tap **Allow** on the *"Allow USB debugging?"* prompt. On a PC you use regularly, you can select *Always allow from this computer*.

### Start USB Streaming
1. Open **FeatherCam** on your phone and tap **Start camera**.
2. Open **FeatherCam** on Windows, select **USB**, and pick your device (click **Refresh** if you just plugged it in).
3. Click **Connect**. FeatherCam runs `adb forward` automatically and begins streaming.

### Check USB setup progress

While USB mode is selected, the inspector shows **USB setup · N of 6 ready** with a button to open the checklist. The same checklist is under **FeatherCam → Setup guide → USB**. Every step reads live status from your PC and phone and checks itself off when verified:

1. **Install ADB on this PC** — checked when `adb` is found in PATH, the Android SDK, FeatherCam's own tools folder, or Scoop folders. **Install ADB** downloads Google's Platform Tools with no package manager required; winget and Scoop commands are listed as alternatives.
2. **Install the virtual webcam driver** — checked when the FeatherCam filter is registered. **Install driver** runs the bundled installer and downloads the verified filter if needed.
3. **Install a video decoder** — checked when Windows Media Foundation or FFmpeg can decode video. If both are missing, the step shows the `winget install Gyan.FFmpeg` command with a Scoop alternative. Restart FeatherCam after installing.
4. **Turn on USB debugging and plug in your phone** — checked when `adb` lists your phone as authorized. An unauthorized or offline phone shows the exact prompt to answer.
5. **Start the phone camera and connect** — checked when the phone streams to FeatherCam. The step includes **Connect** once step 4 passes.
6. **Choose FeatherCam in your recording app** — checked when OBS, Zoom, or another app opens the virtual webcam.

The first unfinished step is marked **Next step** with its fix. Steps that are already done stay checked even if an earlier one needs attention.

### Use the phone as a microphone

1. On your phone, allow microphone access when FeatherCam asks during the first **Start camera** after updating the Android app. If you missed the prompt, enable **Microphone** for FeatherCam in Android Settings.
2. On Windows, install [VB-CABLE](https://vb-audio.com/Cable/) once. It creates a virtual playback device, `CABLE Input`, and a virtual recording device, `CABLE Output`.
3. In FeatherCam, turn on **Phone mic** under **Microphone** and set **Play through** to `CABLE Input`. The level bar moves when the phone hears sound.
4. In OBS, Zoom, Discord, or Teams, choose `CABLE Output` as the microphone. In OBS you can add it as an **Audio Input Capture** source.

Phone audio travels inside the same USB or Wi-Fi connection as video. It stops when you turn **Phone mic** off, disconnect, or stop the phone camera. Without a virtual cable, **Play through** still sends phone audio to your speakers or headphones.

### Reuse your settings

FeatherCam saves your desktop settings to `%APPDATA%\FeatherCam\config.json`. Enable **Auto-connect** to reconnect to the last connection when you launch FeatherCam. Enable **Start in tray** to launch with the main window hidden. Choose **Show window** from the tray menu or launch FeatherCam again. Minimize keeps the studio on the taskbar. Closing an active session keeps it running in the tray. To exit completely, choose **FeatherCam > Quit FeatherCam**.

Choose **FeatherCam > Check for updates** to compare the desktop version with the latest published GitHub release. When an update is available, **View update** opens its release page.

On Android, FeatherCam checks GitHub Releases each time it opens. If a newer release exists, an **Update vX.Y.Z** button appears in the top bar and opens its release page. You can also run the same check from **Settings → Check for updates**. Like the desktop app, the check only notifies you; install the new `FeatherCam-android.apk` from that page to update.

---

## 5. Use FeatherCam in OBS, Zoom, Discord, and Browsers

With the driver installed and FeatherCam running, you can select the webcam before your phone connects. It shows a standby card until video arrives.

- In **OBS Studio**, open Sources → `+` → **Video Capture Device** and choose **FeatherCam**.
- In **Zoom**, **Discord**, or **Teams**, choose **FeatherCam** in your video settings.
- In **Chrome** or **Edge**, choose **FeatherCam** in the site's camera settings.

### Framing & Thermal Tips
- **Phone mounted vertically vs. horizontally:** Mount your phone horizontally for native 16:9 widescreen, or mount vertically and use **Rotate 90°** + **Mirror H** right inside the desktop **Framing** bar.
- **Prevent phone overheating during long sessions:** Once your shot is framed, toggle **Phone blackout** (from either Windows or your phone). The phone display turns pure `#000000`, dims backlight to 1%, and detaches the local preview surface while the H.264 stream keeps running. Double-tap the phone screen anytime to wake it.
- **Keep desktop CPU/GPU near zero while recording:** Click the close (`×`) button on the Windows FeatherCam window to minimize it to the **System Tray**. Texture preview uploads pause automatically while the virtual webcam keeps feeding OBS/Zoom at full frame rate. Right-click the tray icon to show the window, flip front/back camera, toggle blackout, or quit.

---

### Record a portrait shot

1. Use the **Landscape** or **Portrait** control in the Windows inspector to choose an output shape. Use **Rotate**, **Mirror H**, and **Flip V** to orient the image.
2. Choose **Auto** to use the phone orientation at camera start. Turning the phone afterward changes the Android viewfinder orientation while the Windows output keeps its shape. Stop and restart the phone camera to recapture its orientation.
3. Leave **Request native portrait webcam** off for a landscape webcam frame with black bars around the portrait image. Select a 16:9 camera format in the receiving app to keep those proportions. For native portrait, enable it and configure the receiving app for **720 × 1280** or **1080 × 1920**, depending on the selected preset. If the app shows a UnityCapture mismatch pattern, turn the option off or reopen the camera in a consumer that supports the matching size.

**Fit** and **Fill** in the Windows toolbar affect the preview only. For a full-height vertical composition in an app that accepts only a landscape webcam format, crop the side bars in that app.

## 6. Troubleshooting

| Symptom | Cause & Fix |
| :--- | :--- |
| **FeatherCam does not appear in the camera list** | Click **Install driver** or run `driver\install.ps1` as Administrator, then reopen your video app. |
| **Desktop banner says `ffmpeg` not found** | Install `ffmpeg` with `winget install Gyan.FFmpeg` (or `scoop install ffmpeg`) and restart FeatherCam so it picks up the updated `PATH`. |
| **Install ADB fails** | Check the internet connection and click **Install ADB** again, or run `winget install --id Google.PlatformTools -e` in a terminal, then click **Refresh** in FeatherCam. |
| **USB device list is empty** | Verify `adb devices` shows your phone as `device` (not `unauthorized`). Unlock your phone and accept the USB debugging dialog, and make sure you are using a data cable (not charge-only). |
| **Wi-Fi cannot connect** | Confirm both phone and laptop are on the same Wi-Fi network (not Guest isolation), and allow `feathercam.exe` through Windows Defender Firewall for Private networks. |
| **Image is sideways or mirrored** | Use **Rotate 90°**, **Mirror H**, or **Flip V** in the desktop **Framing** controls. |
| **High latency on Wi-Fi** | Lower bitrate from `8–12 Mbps` to `4–6 Mbps`, switch to 5 GHz Wi-Fi, or switch to **USB** mode. |
| **Cable bumped mid-recording** | Leave OBS/Zoom open — FeatherCam holds the webcam alive with a `Reconnecting...` card and resumes automatically within ~1–2 seconds of replugging. |
| **Phone mic shows an Android permission message** | Allow microphone access for FeatherCam in Android Settings, then toggle **Phone mic** off and on or reconnect. |
| **Phone mic is silent in OBS or Zoom** | Set **Play through** to your virtual cable's input (for example `CABLE Input`) and choose the matching cable output (`CABLE Output`) as the microphone in the app. |
| **Phone mic option says to update the app** | Install the matching FeatherCam Android APK from the same release as the desktop app. |
