use super::{
    ConnectionState, ConnectionTarget, Intent, PhoneCapabilities, Shared, TransportMode, devices,
};
use crate::protocol::{self, ClientControl, Frame, MessageType, ProtocolError, ServerControl};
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
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
const PEER_TIMEOUT: Duration = Duration::from_secs(8);
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(30);
const USB_WAITING: &str = "USB connected. Open FeatherCam on your phone and tap Start camera.";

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
                Ok(stream) => run_session(shared, stopping, intents, stream, endpoint.mode()),
                Err(error) => (None, Some(error.to_string())),
            };
            if let Some(intent) = intent {
                apply_intent(shared, &mut target, intent);
                forwarded.take();
                retry_at = Instant::now();
            } else {
                let mut shared = shared.lock().unwrap();
                if shared.network_error != error {
                    tracing::warn!(target = ?endpoint, reason = ?error, "Connection interrupted");
                }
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
            forwarded.take();
            retry_at = Instant::now();
        }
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
            tracing::info!(target = ?endpoint, "Connecting to phone");
            shared.end_session();
            shared.snapshot.telemetry.connection_state = ConnectionState::Connecting;
            shared.snapshot.telemetry.transport_mode = endpoint.mode();
            *target = Some(endpoint);
        }
        Intent::Disconnect => {
            tracing::info!("Disconnect requested");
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
    forwarded: &mut Option<devices::Forward>,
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
            match status
                .usb_devices
                .iter()
                .find(|device| device.serial == *serial)
            {
                Some(device) if device.is_ready() => {}
                other => {
                    forwarded.take();
                    let message = status
                        .usb_error
                        .as_deref()
                        .or_else(|| other.map(devices::UsbDevice::guidance))
                        .unwrap_or("Plug in the phone and allow USB debugging.");
                    return Err(io::Error::other(message));
                }
            }
            if forwarded.is_none() {
                *forwarded = Some(devices::Forward::open(serial)?);
            }
            vec![SocketAddr::from((
                Ipv4Addr::LOCALHOST,
                forwarded.as_ref().unwrap().port,
            ))]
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
                stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
                return Ok(stream);
            }
            Err(error) => failure = error,
        }
    }
    forwarded.take();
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
    mode: TransportMode,
) -> (Option<Intent>, Option<String>) {
    let start = Instant::now();
    let failure = Mutex::new(None);
    let (controls, outgoing) = mpsc::sync_channel(24);
    let closed = AtomicBool::new(false);
    let close = |reason: io::Result<()>| {
        if !closed.swap(true, Ordering::AcqRel) {
            *failure.lock().unwrap() = reason.err().map(|error| {
                let ready = shared.lock().unwrap().snapshot.capabilities.is_some();
                session_error(mode, ready, error)
            });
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
                    if shared.lock().unwrap().snapshot.capabilities.is_none() {
                        continue;
                    }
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

fn session_error(mode: TransportMode, ready: bool, error: io::Error) -> String {
    if !ready
        && matches!(
            error.kind(),
            io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::BrokenPipe
                | io::ErrorKind::TimedOut
                | io::ErrorKind::WouldBlock
        )
    {
        return match mode {
            TransportMode::Usb => USB_WAITING.into(),
            TransportMode::Wifi => "FeatherCam did not answer. Check that the phone is streaming and the address is correct.".into(),
        };
    }
    error.to_string()
}

fn protocol_error(error: ProtocolError) -> io::Error {
    match error {
        ProtocolError::Io(error) => error,
        ProtocolError::Truncated(_) => io::Error::new(io::ErrorKind::UnexpectedEof, error),
        _ => io::Error::new(io::ErrorKind::InvalidData, error),
    }
}

fn read_loop(shared: &Mutex<Shared>, stream: &TcpStream) -> io::Result<()> {
    let mut reader = BufReader::with_capacity(64 * 1024, stream);
    while let Some(frame) = protocol::read_frame(&mut reader).map_err(protocol_error)? {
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
                    shared.last_peer_activity = Some(now);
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
                    microphone,
                }) => {
                    if !(2..=4096).contains(&width)
                        || !(2..=4096).contains(&height)
                        || width % 2 != 0
                        || height % 2 != 0
                        || !(1..=60).contains(&fps)
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "The phone reported an invalid video format.",
                        ));
                    }
                    let first = shared.snapshot.capabilities.is_none();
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
                        microphone,
                    });
                    shared.snapshot.telemetry.battery_pct =
                        (battery_pct <= 100).then_some(battery_pct);
                    shared.snapshot.telemetry.audio_available = Some(microphone);
                    if !microphone {
                        shared.snapshot.telemetry.audio_enabled = false;
                    }
                    shared.last_peer_activity = Some(now);
                    if first {
                        tracing::info!(mode = ?shared.snapshot.telemetry.transport_mode, width, height, fps, "Phone handshake completed");
                        shared.snapshot.telemetry.connection_state = ConnectionState::Connected;
                        shared.network_error = None;
                    }
                }
                Ok(ServerControl::Status { ok, message }) => {
                    shared.last_peer_activity = Some(now);
                    if !ok {
                        tracing::warn!(%message, "Phone reported an error");
                        shared.phone_error = Some(message);
                    }
                }
                Ok(ServerControl::MicrophoneStatus { enabled, message }) => {
                    shared.last_peer_activity = Some(now);
                    let telemetry = &mut shared.snapshot.telemetry;
                    telemetry.audio_enabled = enabled;
                    telemetry.audio_error = message.clone();
                    if let Some(message) = message {
                        tracing::warn!(%message, "Phone microphone unavailable");
                    }
                    if !enabled && let Some(audio) = &shared.audio {
                        audio.clear();
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "unrecognized phone control");
                }
            },
            MessageType::AudioPcm => {
                if frame.payload.is_empty() {
                    continue;
                }
                shared.last_peer_activity = Some(now);
                if let Some(audio) = &shared.audio {
                    audio.push(&frame.payload);
                }
            }
            _ => {
                if frame.payload.is_empty() {
                    continue;
                }
                shared.last_peer_activity = Some(now);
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
    let mut requested_initial_keyframe = false;
    send_control(stream, start, &ClientControl::GetCapabilities)?;
    while !closed.load(Ordering::Relaxed) {
        let now = Instant::now();
        let (ping, request_keyframe, peer_deadline) = {
            let mut shared = shared.lock().unwrap();
            let ready = shared.snapshot.capabilities.is_some();
            let peer_deadline = if ready {
                shared.last_peer_activity.unwrap_or(start) + PEER_TIMEOUT
            } else {
                start + HANDSHAKE_TIMEOUT
            };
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
            let request_keyframe =
                ready && (!requested_initial_keyframe || shared.queue.needs_keyframe(now));
            requested_initial_keyframe |= request_keyframe;
            (ping, request_keyframe, peer_deadline)
        };
        if request_keyframe {
            send_control(stream, start, &ClientControl::RequestKeyframe)?;
        }
        if let Some(ping) = ping {
            protocol::write_frame(&mut stream, &ping).map_err(protocol_error)?;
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
    .map_err(protocol_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn half_open_usb_forward_explains_how_to_start_the_camera() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let desktop = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        desktop.set_write_timeout(Some(WRITE_TIMEOUT)).unwrap();
        let (mut forward, _) = listener.accept().unwrap();
        forward
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let shared = Mutex::new(Shared::default());
        shared.lock().unwrap().snapshot.telemetry.connection_state = ConnectionState::Connecting;
        let (_sender, intents) = mpsc::channel();
        let state = &shared;
        thread::scope(|scope| {
            let session = scope.spawn(move || {
                run_session(
                    state,
                    &AtomicBool::new(false),
                    &intents,
                    desktop,
                    TransportMode::Usb,
                )
            });
            let request = protocol::read_frame(&mut forward).unwrap().unwrap();
            assert_eq!(request.msg_type, MessageType::ControlJson);
            assert_eq!(
                shared.lock().unwrap().snapshot.telemetry.connection_state,
                ConnectionState::Connecting
            );
            drop(forward);
            let (intent, error) = session.join().unwrap();
            assert!(intent.is_none());
            assert_eq!(error.as_deref(), Some(USB_WAITING));
            assert!(shared.lock().unwrap().snapshot.capabilities.is_none());
        });
    }

    #[test]
    fn incoming_video_and_controls_refresh_peer_liveness_without_a_pong() {
        for (msg_type, payload) in [
            (MessageType::H264Delta, vec![1]),
            (
                MessageType::ControlJson,
                serde_json::to_vec(&ServerControl::Status {
                    ok: true,
                    message: "Camera ready".into(),
                })
                .unwrap(),
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let desktop = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (mut phone, _) = listener.accept().unwrap();
            protocol::write_frame(
                &mut phone,
                &Frame {
                    msg_type,
                    timestamp_ms: 1,
                    payload,
                },
            )
            .unwrap();
            phone.shutdown(Shutdown::Write).unwrap();
            let shared = Mutex::new(Shared::default());
            let before = Instant::now();
            assert_eq!(
                read_loop(&shared, &desktop).unwrap_err().kind(),
                io::ErrorKind::UnexpectedEof
            );
            let shared = shared.lock().unwrap();
            assert!(
                shared
                    .last_peer_activity
                    .is_some_and(|updated| updated >= before)
            );
            assert!(shared.rtt.is_none());
            assert!(shared.snapshot.capabilities.is_none());
        }
    }
}
