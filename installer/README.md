# Build the Windows installer

Install [Inno Setup 6.3 or a newer 6.x release](https://jrsoftware.org/inno-setup/downloads) and add its install directory to your `PATH`. From the repository root, build the desktop app, verify the driver DLL, and compile the installer.

```powershell
Push-Location desktop
cargo build --release
Pop-Location
powershell -NoProfile -ExecutionPolicy Bypass -File .\driver\install.ps1 -DownloadOnly
iscc .\installer\FeatherCam.iss
```

The output is `dist\FeatherCam-Setup-x64.exe`. The default version is `0.3.2`. To set another version, run `iscc /DAppVersion=0.3.3 .\installer\FeatherCam.iss`.

Setup uses the bundled DLL to register the virtual camera offline. If Setup cannot verify the registration, it logs the failed check and returns exit code `10`.
