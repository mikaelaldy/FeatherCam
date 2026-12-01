use super::{DEFAULT_PORT, Shared};
use mdns_sd::{ScopedIp, ServiceDaemon, ServiceEvent};
use std::{
    io::{self, Read},
    net::{IpAddr, SocketAddr, SocketAddrV6},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const SERVICE: &str = "_feathercam._tcp.local.";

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
            if line.starts_with('*') || line.starts_with("List of devices") {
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
                .unwrap_or(serial)
                .replace('_', " ");
            Some(UsbDevice {
                serial: serial.into(),
                label,
                state: state.into(),
            })
        })
        .collect()
}

pub(super) fn command(program: &str) -> Command {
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

fn adb(args: &[&str]) -> io::Result<String> {
    let mut child = command("adb")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            result => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(result.err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "ADB did not respond")
                }));
            }
        }
    };
    let mut bytes = Vec::new();
    if status.success() {
        child.stdout.take().unwrap().read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    } else {
        child.stderr.take().unwrap().read_to_end(&mut bytes)?;
        let diagnostic = String::from_utf8_lossy(&bytes);
        Err(io::Error::other(if diagnostic.trim().is_empty() {
            format!("ADB exited with {status}")
        } else {
            diagnostic.trim().to_owned()
        }))
    }
}

pub(super) fn forward(serial: &str) -> io::Result<()> {
    adb(&["-s", serial, "forward", "tcp:47470", "tcp:47470"]).map(drop)
}

pub(super) fn remove_forward(serial: &str) {
    let _ = adb(&["-s", serial, "forward", "--remove", "tcp:47470"]);
}

pub(super) fn scan_usb(shared: &Mutex<Shared>, refresh: Receiver<()>) {
    loop {
        let result = adb(&["devices", "-l"]);
        {
            let mut shared = shared.lock().unwrap();
            shared.snapshot.telemetry.adb_available =
                Some(!matches!(&result, Err(error) if error.kind() == io::ErrorKind::NotFound));
            shared.snapshot.usb_devices =
                result.as_deref().map(parse_adb_devices).unwrap_or_default();
            shared.snapshot.usb_error = result
                .err()
                .filter(|e| e.kind() != io::ErrorKind::NotFound)
                .map(|e| e.to_string());
        }
        match refresh.recv_timeout(Duration::from_secs(1)) {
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
        let devices = parse_adb_devices(
            "* daemon not running; starting now at tcp:5037\r\n* daemon started successfully\r\n\
             List of devices attached\r\n\r\n\
             ABC\tdevice product:x model:Pixel_8 device:y transport_id:1\r\n\
             XYZ unauthorized usb:1-2\r\n\
             emulator-5554 offline\r\n\
             RST no permissions (missing udev rules)\r\n",
        );
        assert_eq!(devices.len(), 4);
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
        assert!(parse_adb_devices("List of devices attached\n").is_empty());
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
