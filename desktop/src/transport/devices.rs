use super::{DEFAULT_PORT, Shared};
use mdns_sd::{ScopedIp, ServiceDaemon, ServiceEvent};
use std::{
    ffi::{OsStr, OsString},
    io::{self, Read},
    net::{IpAddr, SocketAddr, SocketAddrV6},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const SERVICE: &str = "_feathercam._tcp.local.";
const ADB_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_ADB_OUTPUT: u64 = 128 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UsbDevice {
    pub serial: String,
    pub label: String,
    pub state: String,
}

impl UsbDevice {
    pub fn is_ready(&self) -> bool {
        self.state == "device"
    }

    pub fn guidance(&self) -> &'static str {
        match self.state.as_str() {
            "device" => "USB debugging is ready.",
            "unauthorized" => "Unlock your phone and tap Allow USB debugging.",
            "offline" => {
                "ADB sees the phone as offline. Reconnect the USB cable and unlock the phone."
            }
            "no permissions" => {
                "ADB cannot access the phone. Check the USB driver or device permissions."
            }
            _ => "Start Android normally and enable USB debugging.",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WifiDevice {
    pub id: String,
    pub label: String,
    pub addresses: Vec<SocketAddr>,
}

pub fn manual_address(input: &str) -> Option<SocketAddr> {
    let input = input.trim();
    input
        .parse::<SocketAddr>()
        .ok()
        .or_else(|| {
            input
                .strip_prefix('[')
                .and_then(|ip| ip.strip_suffix(']'))
                .unwrap_or(input)
                .parse::<IpAddr>()
                .ok()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        })
        .filter(|address| address.port() != 0 && !address.ip().is_unspecified())
}

fn parse_adb_devices(output: &str) -> Vec<UsbDevice> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with('*')
                || ["List of devices", "adb:", "error:", "warning:"]
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
            {
                return None;
            }
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            let state = fields.next()?;
            let state = if state == "no" && fields.next() == Some("permissions") {
                "no permissions"
            } else {
                state
            };
            let label = fields
                .find_map(|field| field.strip_prefix("model:"))
                .filter(|model| !model.is_empty())
                .map_or_else(|| serial.to_owned(), |model| model.replace('_', " "));
            Some(UsbDevice {
                serial: serial.into(),
                label,
                state: state.into(),
            })
        })
        .collect()
}

pub(super) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = &mut command;
    command
}

fn adb_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(path) = windows_adb_path(
            std::env::var_os("PATH").as_deref(),
            std::env::var_os("ANDROID_HOME"),
            std::env::var_os("ANDROID_SDK_ROOT"),
            std::env::var_os("LOCALAPPDATA")
                .filter(|home| !home.is_empty())
                .map(|home| {
                    PathBuf::from(home)
                        .join("Android")
                        .join("Sdk")
                        .into_os_string()
                }),
            std::env::var_os("USERPROFILE"),
            std::env::var_os("SCOOP"),
        ) {
            return path;
        }
        if let Some(path) = feathercam_adb(std::env::var_os("LOCALAPPDATA")) {
            return path;
        }
        PathBuf::from("adb.exe")
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("PATH")
            .into_iter()
            .flat_map(|paths: OsString| std::env::split_paths(&paths).collect::<Vec<_>>())
            .map(|dir| dir.join("adb"))
            .find(|file| file.is_file())
            .unwrap_or_else(|| PathBuf::from("adb"))
    }
}

/// Platform Tools installed by FeatherCam's own `Install ADB` button.
#[cfg(windows)]
fn feathercam_adb(local_app_data: Option<OsString>) -> Option<PathBuf> {
    let directory = local_app_data.filter(|directory| !directory.is_empty())?;
    let adb = PathBuf::from(directory)
        .join("FeatherCam")
        .join("platform-tools")
        .join("adb.exe");
    adb.is_file().then_some(adb)
}

#[cfg(windows)]
fn windows_adb_path(
    path: Option<&OsStr>,
    android_home: Option<OsString>,
    sdk_root: Option<OsString>,
    local_sdk: Option<OsString>,
    user_profile: Option<OsString>,
    scoop: Option<OsString>,
) -> Option<PathBuf> {
    use crate::process::{executable_candidates, resolve_shim};

    let sdk_roots = [android_home, sdk_root, local_sdk]
        .into_iter()
        .flatten()
        .filter(|root| !root.is_empty())
        .map(PathBuf::from);
    let default_scoop = user_profile
        .filter(|profile| !profile.is_empty())
        .map(|profile| PathBuf::from(profile).join("scoop"));
    let custom_scoop = scoop.filter(|root| !root.is_empty()).map(PathBuf::from);
    let scoop_roots = [default_scoop, custom_scoop]
        .into_iter()
        .flatten()
        .flat_map(|root| {
            ["android-clt", "adb"].map(|package| root.join("apps").join(package).join("current"))
        });
    let installed_adb = sdk_roots
        .chain(scoop_roots)
        .map(|root| root.join("platform-tools").join("adb.exe"));

    let mut unresolved_shim = None;
    for executable in executable_candidates("adb.exe", path)
        .chain(installed_adb)
        .filter(|file| file.is_file())
    {
        if let Some(resolved) = resolve_shim(&executable) {
            return Some(resolved);
        }
        unresolved_shim.get_or_insert(executable);
    }
    unresolved_shim
}

fn read_adb_pipe(mut pipe: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = (&mut pipe)
            .take(MAX_ADB_OUTPUT)
            .read_to_end(&mut bytes)
            .and_then(|_| io::copy(&mut pipe, &mut io::sink()))
            .map(|_| bytes);
        let _ = send.send(result);
    });
    receive
}

fn adb(path: &Path, args: &[&str]) -> io::Result<String> {
    run_adb(path, args, Some(ADB_TIMEOUT))
}

fn run_adb(path: &Path, args: &[&str], timeout: Option<Duration>) -> io::Result<String> {
    let mut child = command(path)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Drain both pipes while the ADB client runs. A cold server may take several seconds.
    let stdout = read_adb_pipe(child.stdout.take().unwrap());
    let stderr = read_adb_pipe(child.stderr.take().unwrap());
    let timed_out = || {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "ADB did not respond. Check Platform Tools and try again.",
        )
    };
    let deadline = timeout.map(|duration| Instant::now() + duration);
    let status = if let Some(deadline) = deadline {
        loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(result.err().unwrap_or_else(timed_out));
                }
            }
        }
    } else {
        child.wait()?
    };
    let pipe = if status.success() { stdout } else { stderr };
    let bytes = match deadline {
        Some(deadline) => pipe
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| timed_out())??,
        None => pipe
            .recv()
            .map_err(|error| io::Error::other(error.to_string()))??,
    };
    if status.success() {
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    } else {
        let diagnostic = String::from_utf8_lossy(&bytes);
        Err(io::Error::other(if diagnostic.trim().is_empty() {
            format!("ADB exited with {status}")
        } else {
            diagnostic.trim().to_owned()
        }))
    }
}

fn parse_forward_port(output: &str) -> Option<u16> {
    let mut ports = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('*'));
    let line = ports.next()?;
    let port = line.strip_prefix("tcp:").unwrap_or(line).parse().ok()?;
    (port != 0 && ports.next().is_none()).then_some(port)
}

fn listed_ports(output: &str, serial: &str, remote: &str) -> Vec<u16> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let device = fields.next()?;
            let local = fields.next()?.strip_prefix("tcp:")?;
            if device != serial || fields.next()? != remote {
                return None;
            }
            parse_forward_port(local)
        })
        .collect()
}

pub(super) struct Forward {
    path: PathBuf,
    serial: String,
    pub port: u16,
}

impl Forward {
    pub fn open(serial: &str) -> io::Result<Self> {
        let path = adb_path();
        let port = allocate_port(serial, |args| adb(&path, args))?;
        tracing::info!(adb = %path.display(), %serial, port, "USB forward ready");
        Ok(Self {
            path,
            serial: serial.to_owned(),
            port,
        })
    }
}

fn allocate_port(
    serial: &str,
    mut adb: impl FnMut(&[&str]) -> io::Result<String>,
) -> io::Result<u16> {
    let remote = format!("tcp:{DEFAULT_PORT}");
    let before = listed_ports(&adb(&["forward", "--list"])?, serial, &remote);
    let automatic_error = match adb(&["-s", serial, "forward", "--no-rebind", "tcp:0", &remote]) {
        Ok(output) => {
            if let Some(port) = parse_forward_port(&output) {
                return Ok(port);
            }
            // Some clients omit the assigned port. Identify only a newly added rule.
            let after = listed_ports(&adb(&["forward", "--list"])?, serial, &remote);
            let mut added = after.into_iter().filter(|port| !before.contains(port));
            match (added.next(), added.next()) {
                (Some(port), None) => return Ok(port),
                (None, None) => io::Error::other("ADB did not report an assigned port"),
                _ => {
                    return Err(io::Error::other(
                        "ADB reported multiple new USB ports. Update Android Platform Tools and retry.",
                    ));
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::Other => error,
        Err(error) => return Err(error),
    };
    // Older ADB versions can reject tcp:0. Avoid replacing another app's forwarding rule.
    adb(&["-s", serial, "forward", "--no-rebind", &remote, &remote]).map_err(|fallback| {
        io::Error::other(format!(
            "Could not forward the USB connection. Automatic port: {automatic_error}. Port {DEFAULT_PORT}: {fallback}"
        ))
    })?;
    Ok(DEFAULT_PORT)
}

impl Drop for Forward {
    fn drop(&mut self) {
        let local = format!("tcp:{}", self.port);
        match adb(
            &self.path,
            &["-s", &self.serial, "forward", "--remove", &local],
        ) {
            Ok(_) => {
                tracing::debug!(serial = %self.serial, port = self.port, "USB forward removed")
            }
            Err(error) => {
                tracing::debug!(serial = %self.serial, port = self.port, %error, "USB forward cleanup returned an error")
            }
        }
    }
}

pub(super) fn scan_usb(shared: &Mutex<Shared>, stopping: &AtomicBool, refresh: Receiver<()>) {
    while !stopping.load(Ordering::Relaxed) {
        let path = adb_path();
        let scan_path = path.clone();
        let (finished, scan) = mpsc::channel();
        // The daemon must be able to acknowledge startup to this client. Keep one scan
        // in flight, even when startup takes longer than the status threshold.
        thread::spawn(move || {
            let _ = finished.send(run_adb(&scan_path, &["devices", "-l"], None));
        });
        let started = Instant::now();
        let mut slow = false;
        let result = loop {
            match scan.recv_timeout(Duration::from_millis(200)) {
                Ok(result) => break result,
                Err(RecvTimeoutError::Disconnected) => {
                    break Err(io::Error::other("ADB scan stopped"));
                }
                Err(RecvTimeoutError::Timeout) => {
                    if stopping.load(Ordering::Relaxed) {
                        return;
                    }
                    if !slow && started.elapsed() >= ADB_TIMEOUT {
                        slow = true;
                        let mut shared = shared.lock().unwrap();
                        shared.snapshot.adb_path = Some(path.clone());
                        shared.snapshot.usb_error = Some("ADB is taking longer than expected to scan for phones. Check the USB cable and unlock your phone.".into());
                        tracing::warn!(adb = %path.display(), "Waiting for ADB device scan");
                    }
                }
            }
        };
        let available = !matches!(&result, Err(error) if error.kind() == io::ErrorKind::NotFound);
        let devices = result.as_deref().ok().map(parse_adb_devices);
        let error = result.err().map(|error| {
            if available {
                error.to_string()
            } else {
                "Install Android Platform Tools or switch to Wi-Fi.".into()
            }
        });
        {
            let mut shared = shared.lock().unwrap();
            let snapshot = &mut shared.snapshot;
            if snapshot.adb_path.as_ref() != Some(&path)
                || snapshot.usb_error != error
                || devices
                    .as_ref()
                    .is_some_and(|next| *next != snapshot.usb_devices)
            {
                tracing::info!(adb = %path.display(), ?devices, ?error, "USB device scan changed");
            }
            snapshot.adb_path = Some(path);
            snapshot.telemetry.adb_available = Some(available);
            if let Some(devices) = devices {
                snapshot.usb_devices = devices;
            } else if !available {
                snapshot.usb_devices.clear();
            }
            snapshot.usb_error = error;
        }
        match refresh.recv_timeout(Duration::from_secs(2)) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

pub(super) fn browse_wifi(shared: Arc<Mutex<Shared>>, stopping: Arc<AtomicBool>) {
    let result = (|| {
        let daemon = ServiceDaemon::new()?;
        let result = daemon.browse(SERVICE);
        if let Ok(events) = &result {
            while !stopping.load(Ordering::Relaxed) {
                if events.is_disconnected() {
                    shared.lock().unwrap().snapshot.wifi_error = Some(
                        "Nearby phone discovery stopped. Enter the phone's IP address.".into(),
                    );
                    break;
                }
                match events.recv_timeout(Duration::from_millis(250)) {
                    Ok(ServiceEvent::ServiceResolved(service)) => {
                        let mut addresses: Vec<_> = service
                            .get_addresses()
                            .iter()
                            .map(|ip| match ip {
                                ScopedIp::V6(v6) => SocketAddr::V6(SocketAddrV6::new(
                                    *v6.addr(),
                                    service.get_port(),
                                    0,
                                    v6.scope_id().index,
                                )),
                                _ => SocketAddr::new(ip.to_ip_addr(), service.get_port()),
                            })
                            .collect();
                        addresses.sort_unstable();
                        if addresses.is_empty() {
                            continue;
                        }
                        let id = service.get_fullname().to_owned();
                        let label = service
                            .get_property_val_str("model")
                            .filter(|model| !model.is_empty())
                            .unwrap_or_else(|| id.trim_end_matches(SERVICE).trim_end_matches('.'))
                            .to_owned();
                        let mut shared = shared.lock().unwrap();
                        let devices = &mut shared.snapshot.wifi_devices;
                        devices.retain(|device| device.id != id);
                        devices.push(WifiDevice {
                            id,
                            label,
                            addresses,
                        });
                        devices.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
                    }
                    Ok(ServiceEvent::ServiceRemoved(_, id)) => {
                        shared
                            .lock()
                            .unwrap()
                            .snapshot
                            .wifi_devices
                            .retain(|device| device.id != id);
                    }
                    _ => {}
                }
            }
        }
        let _ = daemon.shutdown();
        result.map(drop)
    })();
    if let Err(error) = result {
        shared.lock().unwrap().snapshot.wifi_error = Some(error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_and_ignores_daemon_messages() {
        let devices = parse_adb_devices(concat!(
            "* daemon not running; starting now at tcp:5037\r\n",
            "* daemon started successfully\r\n",
            "List of devices attached\r\n\r\n",
            "ABC\tdevice product:x model:Pixel_8 device:y transport_id:1\r\n",
            "XYZ unauthorized usb:1-2\r\n",
            "emulator-5554 offline\r\n",
            "RST no permissions (missing udev rules)\r\n",
            "OTHER recovery\r\n",
        ));
        assert_eq!(devices.len(), 5);
        assert_eq!(
            devices[0],
            UsbDevice {
                serial: "ABC".into(),
                label: "Pixel 8".into(),
                state: "device".into()
            }
        );
        assert!(devices[0].is_ready());
        assert_eq!(devices[1].state, "unauthorized");
        assert!(!devices[2].is_ready());
        assert_eq!(devices[3].state, "no permissions");
        assert_eq!(devices[4].state, "recovery");
        assert!(devices[1].guidance().contains("Allow USB debugging"));
        assert!(parse_adb_devices("List of devices attached\n").is_empty());
    }

    #[test]
    fn parses_forward_output_and_filters_rules_by_device_and_remote_port() {
        for output in [
            "49152\r\n",
            "* daemon started successfully\r\ntcp:49152\r\n",
        ] {
            assert_eq!(parse_forward_port(output), Some(49152));
        }
        for output in ["0", "", "65536", "49152\n49153", "cannot bind listener"] {
            assert_eq!(parse_forward_port(output), None);
        }
        let rules = "one tcp:49152 tcp:47470\ntwo tcp:47470 tcp:47470\none tcp:49153 tcp:8\n";
        assert_eq!(listed_ports(rules, "one", "tcp:47470"), vec![49152]);
    }

    #[test]
    fn recovers_an_unreported_port_without_reusing_stale_rules() {
        let mut replies = [
            "one tcp:49152 tcp:47470\n",
            "",
            "one tcp:49152 tcp:47470\none tcp:49154 tcp:47470\ntwo tcp:49155 tcp:47470\n",
        ]
        .into_iter();
        assert_eq!(
            allocate_port("one", |_| Ok(replies.next().unwrap().to_owned())).unwrap(),
            49154
        );
    }

    #[test]
    fn legacy_forward_cannot_rebind_an_existing_fixed_port() {
        let mut seen = Vec::new();
        let error = allocate_port("one", |args| {
            seen.push(args.join(" "));
            match seen.len() {
                1 => Ok("two tcp:47470 tcp:47470\n".into()),
                2 => Err(io::Error::other("unsupported port")),
                _ => Err(io::Error::other("already bound")),
            }
        })
        .unwrap_err();
        assert!(error.to_string().contains("already bound"));
        assert_eq!(
            seen,
            [
                "forward --list",
                "-s one forward --no-rebind tcp:0 tcp:47470",
                "-s one forward --no-rebind tcp:47470 tcp:47470",
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn resolves_adb_path_shim_and_sdk_locations() {
        let root = std::env::temp_dir().join(format!("feathercam-adb-test-{}", std::process::id()));
        let shim = root.join("shims");
        let tools = root.join("sdk").join("platform-tools");
        let local = root.join("local").join("platform-tools");
        for dir in [&shim, &tools, &local] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("adb.exe"), []).unwrap();
        }
        let sdk_adb = tools.join("adb.exe");
        std::fs::write(
            shim.join("adb.shim"),
            format!("path = \"{}\"\n", sdk_adb.display()),
        )
        .unwrap();
        let missing = root.join("missing").into_os_string();
        let sdk = tools.parent().unwrap().as_os_str().to_owned();
        let local_sdk = local.parent().unwrap().as_os_str().to_owned();
        assert_eq!(
            windows_adb_path(Some(shim.as_os_str()), None, None, None, None, None),
            Some(sdk_adb.clone())
        );
        assert_eq!(
            windows_adb_path(None, Some(sdk.clone()), None, None, None, None),
            Some(sdk_adb.clone())
        );
        assert_eq!(
            windows_adb_path(
                None,
                Some(missing),
                Some(sdk),
                Some(local_sdk.clone()),
                None,
                None
            ),
            Some(sdk_adb)
        );
        assert_eq!(
            windows_adb_path(None, None, None, Some(local_sdk), None, None),
            Some(local.join("adb.exe"))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn finds_adb_downloaded_into_feathercams_own_folder() {
        let root =
            std::env::temp_dir().join(format!("feathercam-owned-adb-{}", std::process::id()));
        let local = root.join("local");
        let adb = local
            .join("FeatherCam")
            .join("platform-tools")
            .join("adb.exe");
        assert_eq!(feathercam_adb(Some(local.clone().into_os_string())), None);
        std::fs::create_dir_all(adb.parent().unwrap()).unwrap();
        std::fs::write(&adb, []).unwrap();
        assert_eq!(feathercam_adb(Some(local.into_os_string())), Some(adb));
        assert_eq!(feathercam_adb(None), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn resolves_unquoted_adb_shim_path() {
        let root =
            std::env::temp_dir().join(format!("feathercam-unquoted-shim-{}", std::process::id()));
        let target = root.join("platform tools").join("adb.exe");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, []).unwrap();
        std::fs::write(root.join("adb.exe"), []).unwrap();
        std::fs::write(
            root.join("adb.shim"),
            format!("path = {}\n", target.display()),
        )
        .unwrap();

        assert_eq!(
            windows_adb_path(Some(root.as_os_str()), None, None, None, None, None),
            Some(target)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn skips_unresolved_adb_shim_for_later_path_or_sdk() {
        let root =
            std::env::temp_dir().join(format!("feathercam-broken-shim-{}", std::process::id()));
        let shims = root.join("shims");
        let sdk = root.join("sdk");
        let tools = sdk.join("platform-tools");
        let shim = shims.join("adb.exe");
        let adb = tools.join("adb.exe");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(&shim, []).unwrap();
        std::fs::write(
            shim.with_extension("shim"),
            format!("path = \"{}\"\n", root.join("missing.exe").display()),
        )
        .unwrap();
        std::fs::write(&adb, []).unwrap();
        let path = std::env::join_paths([&shims, &tools]).unwrap();

        assert_eq!(
            windows_adb_path(Some(&path), None, None, None, None, None),
            Some(adb.clone())
        );
        assert_eq!(
            windows_adb_path(
                Some(shims.as_os_str()),
                Some(sdk.into_os_string()),
                None,
                None,
                None,
                None
            ),
            Some(adb)
        );
        assert_eq!(
            windows_adb_path(Some(shims.as_os_str()), None, None, None, None, None),
            Some(shim)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn finds_adb_under_default_and_custom_scoop_roots() {
        let root =
            std::env::temp_dir().join(format!("feathercam-scoop-adb-{}", std::process::id()));
        let profile = root.join("profile");
        let scoop = root.join("custom scoop");
        let default_adb = profile.join("scoop/apps/adb/current/platform-tools/adb.exe");
        let custom_adb = scoop.join("apps/android-clt/current/platform-tools/adb.exe");
        for adb in [&default_adb, &custom_adb] {
            std::fs::create_dir_all(adb.parent().unwrap()).unwrap();
            std::fs::write(adb, []).unwrap();
        }
        std::fs::write(root.join("adb.exe"), []).unwrap();
        std::fs::write(root.join("adb.shim"), "path = missing.exe\n").unwrap();

        assert_eq!(
            windows_adb_path(
                Some(root.as_os_str()),
                None,
                None,
                None,
                Some(profile.into_os_string()),
                None
            ),
            Some(default_adb)
        );
        assert_eq!(
            windows_adb_path(
                Some(root.as_os_str()),
                None,
                None,
                None,
                None,
                Some(scoop.into_os_string())
            ),
            Some(custom_adb)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parses_manual_ipv4_ipv6_and_port() {
        for (input, expected) in [
            (" 127.0.0.1 ", "127.0.0.1:47470"),
            ("192.168.1.4:48000", "192.168.1.4:48000"),
            ("::1", "[::1]:47470"),
            ("[::1]:48000", "[::1]:48000"),
        ] {
            assert_eq!(manual_address(input).unwrap().to_string(), expected);
        }
        for input in ["phone.local", "127.0.0.1:0", "127.0.0.1:65536", ""] {
            assert!(manual_address(input).is_none());
        }
    }
}
