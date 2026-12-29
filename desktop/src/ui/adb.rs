use std::{
    env,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
};

pub const DOWNLOAD_URL: &str =
    "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `%LOCALAPPDATA%\FeatherCam`, shared with the ADB lookup in `transport`.
pub fn install_dir() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(|directory| PathBuf::from(directory).join("FeatherCam"))
}

/// Downloads Google's official Platform Tools into FeatherCam's own folder.
/// No package manager is required. Returns the path to the installed `adb.exe`.
pub fn install() -> Result<PathBuf, String> {
    let root = install_dir().ok_or_else(|| "LOCALAPPDATA is not available.".to_owned())?;
    let script = format!(
        "$ErrorActionPreference = 'Stop'; \
         $root = Join-Path $env:LOCALAPPDATA 'FeatherCam'; \
         New-Item -ItemType Directory -Force -Path $root | Out-Null; \
         $zip = Join-Path $root 'platform-tools.zip'; \
         try {{ \
             Invoke-WebRequest -UseBasicParsing -Uri '{DOWNLOAD_URL}' -OutFile $zip; \
             Expand-Archive -LiteralPath $zip -DestinationPath $root -Force \
         }} finally {{ \
             Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue \
         }}"
    );
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("Could not start PowerShell: {error}"))?;
    let adb = root.join("platform-tools").join("adb.exe");
    if !output.status.success() || !adb.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        return Err(if detail.is_empty() {
            "Could not download Android Platform Tools. Check your internet connection and try again."
                .into()
        } else {
            format!(
                "Could not download Android Platform Tools. {}",
                detail.chars().take(240).collect::<String>()
            )
        });
    }
    Ok(adb)
}
