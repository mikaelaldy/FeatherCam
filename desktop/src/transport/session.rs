use super::{ConnectionState, ConnectionTarget, Intent, PhoneCapabilities, Shared, devices};
use crate::protocol::{self, ClientControl, Frame, MessageType, ServerControl};
use std::{
    io::{self, BufReader},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

const RETRY_INTERVAL: Duration = Duration::from_secs(1);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(1);
const PEER_TIMEOUT: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(30);

pub(super) fn supervise(shared: &Mutex<Shared>, stopping: &AtomicBool, intents: &Receiver<Intent>) {
    let mut target = None;
    let mut forwarded = None;
    let mut retry_at = Instant::now();
    while !stopping.load(Ordering::Relaxed) {
        if let Some(endpoint) = &target
            && Instant::now() >= retry_at
        {
            let result = connect(shared, endpoint, &mut forwarded);
            let (intent, error) = match result {
                Ok(stream) => run_session(shared, stopping, intents, stream),
                Err(error) => (None, Some(error.to_string())),
            };
            if let Some(intent) = intent {
                apply_intent(shared, &mut target, intent);
                remove_forward(&mut forwarded);
                retry_at = Instant::now();
            } else {
                let mut shared = shared.lock().unwrap();
                shared.end_session();
                shared.snapshot.telemetry.connection_state = ConnectionState::Reconnecting;
                shared.network_error = error;
                retry_at = Instant::now() + RETRY_INTERVAL;
            }
            continue;
        }
        let wait = target
            .as_ref()
            .map(|_| retry_at.saturating_duration_since(Instant::now()));
        let intent = match wait {
            Some(wait) => match intents.recv_timeout(wait) {
                Ok(intent) => intent,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match intents.recv() {
                Ok(intent) => intent,
                Err(_) => break,
            },
        };
        if apply_intent(shared, &mut target, intent) {
            remove_forward(&mut forwarded);
            retry_at = Instant::now();
        }
    }
    remove_forward(&mut forwarded);
}

fn remove_forward(forwarded: &mut Option<String>) {
    if let Some(serial) = forwarded.take() {
        devices::remove_forward(&serial);
    }
}

fn apply_intent(
    shared: &Mutex<Shared>,
    target: &mut Option<ConnectionTarget>,
    intent: Intent,
) -> bool {
    let mut shared = shared.lock().unwrap();
    match intent {
        Intent::Connect(endpoint) => {
            shared.end_session();
            shared.snapshot.telemetry.connection_state = ConnectionState::Connecting;
            shared.snapshot.telemetry.transport_mode = endpoint.mode();
            *target = Some(endpoint);
        }
        Intent::Disconnect => {
            shared.end_session();
            shared.snapshot.telemetry.connection_state = ConnectionState::Disconnected;
            *target = None;
        }
        Intent::Control(_) => return false,
    }
    shared.network_error = None;
    true
}

fn connect(
    shared: &Mutex<Shared>,
    target: &ConnectionTarget,
    forwarded: &mut Option<String>,
) -> io::Result<TcpStream> {
    let addresses = match target {
        ConnectionTarget::Usb(serial) => {
            let status = shared.lock().unwrap().snapshot.clone();
            if status.telemetry.adb_available == Some(false) {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Install ADB to use USB.",
                ));
            }
            if !status
                .usb_devices
                .iter()
                .any(|device| device.serial == *serial && device.is_ready())
            {
                return Err(io::Error::other(
                    "Plug in the phone and allow USB debugging.",
                ));
            }
            devices::forward(serial)?;
            *forwarded = Some(serial.clone());
            vec![SocketAddr::from((Ipv4Addr::LOCALHOST, super::DEFAULT_PORT))]
        }
        ConnectionTarget::Discovered(id) => shared
            .lock()
            .unwrap()
            .snapshot
            .wifi_devices
            .iter()
            .find(|device| device.id == *id)
            .map(|device| device.addresses.clone())
            .ok_or_else(|| io::Error::other("The phone is unavailable on Wi-Fi."))?,
        ConnectionTarget::Manual(address) => vec![*address],
    };
    let started = Instant::now();
    let mut failure = io::Error::other("The phone has no reachable address.");
    for address in addresses {
        let remaining = RETRY_INTERVAL.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining.min(Duration::from_millis(450))) {
            Ok(stream) => {
                stream.set_nodelay(true)?;
                stream.set_write_timeout(Some(Duration::from_millis(400)))?;
                return Ok(stream);
            }
            Err(error) => failure = error,
        }
    }
    Err(io::Error::new(
        failure.kind(),
        format!("Could not reach the phone. {failure}"),
    ))
}

fn run_session(
    shared: &Mutex<Shared>,
    stopping: &AtomicBool,
    intents: &Receiver<Intent>,
    stream: TcpStream,
) -> (Option<Intent>, Option<String>) {
    let start = Instant::now();
    {
        let mut shared = shared.lock().unwrap();
        shared.snapshot.telemetry.connection_state = ConnectionState::Connected;
        shared.network_error = None;
        shared.queue.reset(start);
    }
    let failure = Mutex::new(None);
    let (controls, outgoing) = mpsc::sync_channel(24);
    let closed = AtomicBool::new(false);
    let close = |reason: io::Result<()>| {
        if !closed.swap(true, Ordering::AcqRel) {
            *failure.lock().unwrap() = reason.err().map(|error| error.to_string());
            let _ = stream.shutdown(Shutdown::Both);
        }
    };
    let intent = thread::scope(|scope| {
        scope.spawn(|| close(read_loop(shared, &stream)));
        let writer_stream = &stream;
        let writer_closed = &closed;
        let writer_close = &close;
        scope.spawn(move || {
            writer_close(write_loop(
                shared,
                writer_stream,
                &outgoing,
                writer_closed,
                start,
            ))
        });
        while !closed.load(Ordering::Acquire) && !stopping.load(Ordering::Relaxed) {
            match intents.recv_timeout(POLL) {
                Ok(Intent::Control(command)) => {
                    if controls.try_send(command).is_err() {
                        shared.lock().unwrap().phone_error =
                            Some("Phone controls are busy. Try again.".into());
                    }
                }
                Ok(change) => {
                    close(Ok(()));
                    return Some(change);
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        close(Ok(()));
        None
    });
    (intent, failure.into_inner().unwrap())
}

fn read_loop(shared: &Mutex<Shared>, stream: &TcpStream) -> io::Result<()> {
    let mut reader = BufReader::with_capacity(64 * 1024, stream);
    while let Some(frame) = protocol::read_frame(&mut reader).map_err(io::Error::other)? {
        let now = Instant::now();
        let mut shared = shared.lock().unwrap();
        match frame.msg_type {
            MessageType::Heartbeat if frame.payload.is_empty() => {
                if let Some(index) = shared
                    .pings
                    .iter()
                    .position(|(timestamp, _)| *timestamp == frame.timestamp_ms)
                {
                    let (_, sent) = shared.pings.remove(index).unwrap();
                    shared.last_pong = Some(now);
                    shared.rtt = Some(now.duration_since(sent));
                }
            }
            MessageType::Heartbeat => {}
            MessageType::ControlJson => match ServerControl::from_json(&frame.payload) {
                Ok(ServerControl::Capabilities {
                    cameras,
                    active_camera_id,
                    width,
                    height,
                    fps,
                    bitrate_kbps,
                    battery_pct,
                    output_rotation,
                }) => {
                    let changed = shared.snapshot.capabilities.as_ref().is_some_and(|old| {
                        (
                            old.width,
                            old.height,
                            old.fps,
                            old.bitrate_kbps,
                            &old.active_camera_id,
                        ) != (width, height, fps, bitrate_kbps, &active_camera_id)
                    });
                    if changed {
                        shared.queue.reset(now);
                        shared.clear_video();
                    }
                    shared.snapshot.capabilities = Some(PhoneCapabilities {
                        cameras,
                        active_camera_id,
                        width,
                        height,
                        fps,
                        bitrate_kbps,
                        output_rotation,
                    });
                    shared.snapshot.telemetry.battery_pct =
                        (battery_pct <= 100).then_some(battery_pct);
                }
                Ok(ServerControl::Status { ok, message }) => {
                    if !ok {
                        shared.phone_error = Some(message);
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "unrecognized phone control");
                }
            },
            _ => {
                shared.bytes_received += frame.payload.len() as u64;
                shared.queue.store(frame, now);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "The phone disconnected.",
    ))
}

fn write_loop(
    shared: &Mutex<Shared>,
    mut stream: &TcpStream,
    outgoing: &Receiver<ClientControl>,
    closed: &AtomicBool,
    start: Instant,
) -> io::Result<()> {
    let mut next_ping = start;
    let mut next_status = start + Duration::from_secs(15);
    send_control(stream, start, &ClientControl::GetCapabilities)?;
    send_control(stream, start, &ClientControl::RequestKeyframe)?;
    while !closed.load(Ordering::Relaxed) {
        let now = Instant::now();
        let (ping, request_keyframe, peer_deadline) = {
            let mut shared = shared.lock().unwrap();
            let peer_deadline = shared.last_pong.unwrap_or(start) + PEER_TIMEOUT;
            if now >= peer_deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "The phone stopped responding.",
                ));
            }
            let ping = (now >= next_ping).then(|| {
                let timestamp = now.duration_since(start).as_millis() as u32;
                shared
                    .pings
                    .retain(|(_, sent)| now.duration_since(*sent) < PEER_TIMEOUT);
                shared.pings.push_back((timestamp, now));
                next_ping = now + HEARTBEAT_INTERVAL;
                Frame {
                    msg_type: MessageType::Heartbeat,
                    timestamp_ms: timestamp,
                    payload: Vec::new(),
                }
            });
            (ping, shared.queue.needs_keyframe(now), peer_deadline)
        };
        if let Some(ping) = ping {
            protocol::write_frame(&mut stream, &ping).map_err(io::Error::other)?;
        }
        if request_keyframe {
            send_control(stream, start, &ClientControl::RequestKeyframe)?;
        }
        if now >= next_status {
            send_control(stream, start, &ClientControl::GetCapabilities)?;
            next_status = now + Duration::from_secs(15);
        }
        let deadline = peer_deadline.min(next_ping).min(next_status);
        let timeout = POLL.min(deadline.saturating_duration_since(Instant::now()));
        match outgoing.recv_timeout(timeout) {
            Ok(command) => {
                shared.lock().unwrap().phone_error = None;
                send_control(stream, start, &command)?;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

fn send_control(mut stream: &TcpStream, start: Instant, control: &ClientControl) -> io::Result<()> {
    let payload = control.to_json().map_err(io::Error::other)?;
    protocol::write_frame(
        &mut stream,
        &Frame {
            msg_type: MessageType::ControlJson,
            timestamp_ms: start.elapsed().as_millis() as u32,
            payload,
        },
    )
    .map_err(io::Error::other)
}
