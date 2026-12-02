use std::{
    env,
    ffi::{OsStr, OsString},
    io,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::{
    Win32::Foundation::{HINSTANCE, HWND},
    core::{PCWSTR, PWSTR},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(directory: PWSTR, capacity: u32) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: HWND,
        verb: PCWSTR,
        file: PCWSTR,
        parameters: PCWSTR,
        directory: PCWSTR,
        show: i32,
    ) -> HINSTANCE;
}

const SW_SHOWNORMAL: i32 = 1;

pub const COPY_COMMAND: &str =
    r"powershell -NoProfile -ExecutionPolicy Bypass -File .\driver\install.ps1";
const SCRIPT: &str = r"driver\install.ps1";

pub fn find_installer() -> Option<PathBuf> {
    let exe = env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    [0, 2, 3]
        .into_iter()
        .filter_map(|depth| exe_dir?.ancestors().nth(depth))
        .map(|directory| directory.join(SCRIPT))
        .chain(
            env::current_dir()
                .ok()
                .map(|directory| directory.join(SCRIPT)),
        )
        .find(|candidate| candidate.is_file())
}

pub fn copy_command(script: &Path) -> String {
    let path = script.to_string_lossy().replace('\'', "''");
    format!("powershell -NoProfile -ExecutionPolicy Bypass -File '{path}'")
}

pub fn elevate(script: &Path) -> io::Result<()> {
    let mut system = vec![0u16; 260];
    let length = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if length == 0 || length >= system.len() {
        return Err(io::Error::last_os_error());
    }
    let powershell = PathBuf::from(std::ffi::OsString::from_wide(&system[..length]))
        .join(r"WindowsPowerShell\v1.0\powershell.exe");
    let mut args = OsString::from("-NoProfile -ExecutionPolicy Bypass -File \"");
    args.push(script.as_os_str());
    args.push("\"");
    let encode = |value: &OsStr| value.encode_wide().chain([0]).collect::<Vec<_>>();
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            windows_sys::w!("runas"),
            encode(powershell.as_os_str()).as_ptr(),
            encode(&args).as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        return Err(io::Error::other(format!("ShellExecuteW returned {result}")));
    }
    Ok(())
}
