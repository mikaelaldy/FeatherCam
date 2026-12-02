# FeatherCam virtual camera

The scripts install the x64 [Unity Capture DirectShow filter](https://github.com/schellingb/UnityCapture) (MIT). Run these commands from the FeatherCam folder.

```powershell
# Download and check the pinned SHA256. A standard PowerShell window works.
powershell -NoProfile -ExecutionPolicy Bypass -File .\driver\install.ps1 -DownloadOnly

# In 64-bit Windows PowerShell opened as Administrator, install the camera.
powershell -NoProfile -ExecutionPolicy Bypass -File .\driver\install.ps1

# Optional custom camera name
powershell -NoProfile -ExecutionPolicy Bypass -File .\driver\install.ps1 -DeviceName 'FeatherCam'

# In 64-bit Windows PowerShell opened as Administrator, remove the registration.
powershell -NoProfile -ExecutionPolicy Bypass -File .\driver\uninstall.ps1
```

Select **FeatherCam** in your 64-bit camera app, or the name you supplied with `-DeviceName`. Restart Chrome or Edge after the first install so it picks up the camera. Use `-Quiet` on either script to suppress success output. The Windows installer passes `-Offline` to require the bundled DLL.

Keep `driver\bin\UnityCaptureFilter64.dll` in place while the camera is registered. If it went missing, restore it with `-DownloadOnly` before uninstalling. If the hash check fails, move the file aside and download a fresh copy. Unity Capture shares its x64 COM classes across installations. When this copy owns the registration, the uninstaller also removes additional x64 Unity Capture devices.
