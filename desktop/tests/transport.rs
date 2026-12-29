#![cfg(windows)]

use feathercam_desktop::{
    decoder::{
        AutoDecoder, DecoderBackend, FrameDecoder, has_native_decoder, mf::MediaFoundationDecoder,
    },
    protocol::{ClientControl, Frame, MessageType, ServerControl, read_frame, write_frame},
    transport::{ConnectionState, ConnectionTarget, Receiver},
    vcam::{
        FrameTransform, Rotation, UnityCaptureSink,
        standby::{StandbyState, standby_frame},
    },
};
use std::{
    net::{Shutdown, TcpListener, TcpStream},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Command,
    ptr::null,
    slice,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    System::{
        Memory::{
            CreateFileMappingW, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        },
        Threading::{CreateEventW, CreateMutexW, ReleaseMutex, SetEvent, WaitForSingleObject},
    },
};

const MAPPING_SIZE: u32 = 66_355_236;
const INITIAL: (u32, u32) = (64, 48);
const CHANGED: (u32, u32) = (96, 64);
const STEP: Duration = Duration::from_millis(33);

#[test]
fn tcp_connection_waits_for_phone_capabilities() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let receiver = Receiver::start(None, false);
    receiver.connect(ConnectionTarget::Manual(listener.local_addr().unwrap()));
    let mut stream = wait_for("desktop TCP connection", || {
        listener.accept().ok().map(|(s, _)| s)
    });
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let request = read_frame(&mut stream).unwrap().unwrap();
    assert_eq!(
        serde_json::from_slice::<ClientControl>(&request.payload).unwrap(),
        ClientControl::GetCapabilities
    );
    assert_eq!(
        receiver.snapshot().telemetry.connection_state,
        ConnectionState::Connecting
    );
    capabilities(&mut stream, INITIAL).unwrap();
    wait_for("completed protocol handshake", || {
        (receiver.snapshot().telemetry.connection_state == ConnectionState::Connected).then_some(())
    });
}

#[test]
fn media_foundation_decodes_annex_b_and_renegotiates_nv12_on_sps_change() {
    if !native_available() {
        return;
    }
    let mut decoder = MediaFoundationDecoder::new(64, 48).unwrap();
    assert_live_decode(&mut decoder, (64, 48), u32::MAX);
    // 4:2:0 permits even dimensions that are not macroblock-aligned.
    // Changing SPS in-band exercises MFT stream-change handling and cropping.
    assert_live_decode(&mut decoder, (82, 50), 200);
    assert!(decoder.reconfigure(0, 50).is_err());
    decoder.reconfigure(96, 64).unwrap();
    assert!(decoder.try_recv_frame().unwrap().is_none());
    assert_live_decode(&mut decoder, (96, 64), 500);
    decoder.reconfigure(48, 64).unwrap();
    assert_live_decode(&mut decoder, (48, 64), 800);
}

#[test]
fn auto_decoder_uses_media_foundation_for_live_h264() {
    if !native_available() {
        return;
    }
    let mut decoder = AutoDecoder::new(64, 48).unwrap();
    assert_live_decode(&mut decoder, (64, 48), 25);
    assert_eq!(decoder.backend(), DecoderBackend::MediaFoundation);
}

fn native_available() -> bool {
    if has_native_decoder() {
        return true;
    }
    assert!(
        std::env::var_os("FEATHERCAM_REQUIRE_NATIVE_DECODER").is_none(),
        "Media Foundation H.264 decoder is required for this test run"
    );
    eprintln!("Skipping live native decode because the Windows H.264 decoder is unavailable");
    false
}

fn assert_live_decode(decoder: &mut impl FrameDecoder, size: (u32, u32), first_timestamp: u32) {
    let frames = encode(size);
    let mut output = Vec::new();
    for (index, frame) in frames.iter().enumerate() {
        let timestamp = if index == 0 {
            1234
        } else {
            first_timestamp.wrapping_add((index - 1) as u32 * 33)
        };
        decoder.push_nal(&frame.payload, timestamp).unwrap();
        if let Some(decoded) = decoder
            .recv_frame_timeout(Duration::from_millis(50))
            .unwrap()
        {
            assert_eq!((decoded.width, decoded.height), size);
            assert_eq!(decoded.rgba.len(), size.0 as usize * size.1 as usize * 4);
            assert!(decoded.rgba.chunks_exact(4).all(|pixel| pixel[3] == 255));
            assert!(
                decoded
                    .rgba
                    .chunks_exact(4)
                    .any(|pixel| pixel[0].abs_diff(pixel[2]) > 20)
            );
            output.push(decoded.timestamp_ms);
        }
    }
    assert!(output.len() >= 2, "no IDR and P-frame output: {output:?}");
    assert_eq!(
        &output[..2],
        &[first_timestamp, first_timestamp.wrapping_add(33)]
    );
}

#[test]
fn connected_video_holds_the_preview_through_jitter_and_recovers_after_a_stall() {
    if !native_available() {
        return;
    }
    let frames = encode(INITIAL);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let receiver = Receiver::start(None, false);
    receiver.connect(ConnectionTarget::Manual(listener.local_addr().unwrap()));
    let mut stream = wait_for("connection to the test phone", || match listener.accept() {
        Ok((stream, _)) => Some(stream),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(error) => panic!("{error}"),
    });
    stream.set_nonblocking(false).unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let request = read_frame(&mut stream).unwrap().unwrap();
    assert_eq!(request.msg_type, MessageType::ControlJson);
    assert_eq!(
        serde_json::from_slice::<ClientControl>(&request.payload).unwrap(),
        ClientControl::GetCapabilities
    );
    capabilities(&mut stream, INITIAL).unwrap();
    wait_for("initial keyframe request after handshake", || {
        let request = read_frame(&mut stream).unwrap().unwrap();
        if request.msg_type == MessageType::Heartbeat {
            write_frame(&mut stream, &request).unwrap();
            return None;
        }
        assert_eq!(
            serde_json::from_slice::<ClientControl>(&request.payload).unwrap(),
            ClientControl::RequestKeyframe
        );
        Some(())
    });
    let mut delta = frames[2].clone();
    delta.timestamp_ms = 33;
    let sent_at = Instant::now();
    for frame in [&frames[0], &frames[1], &delta] {
        write_frame(&mut stream, frame).unwrap();
    }
    let preview = wait_for("decoded delta before the gap", || {
        receiver
            .snapshot()
            .preview
            .filter(|frame| frame.timestamp_ms == 33)
    });

    thread::sleep(Duration::from_millis(600));
    let snapshot = receiver.snapshot();
    assert_eq!(
        snapshot.telemetry.connection_state,
        ConnectionState::Connected
    );
    assert!(
        snapshot
            .preview
            .is_some_and(|held| Arc::ptr_eq(&held, &preview)),
        "the preview changed during a 600 ms gap"
    );
    assert_eq!(
        snapshot.telemetry.decoder_backend,
        Some(DecoderBackend::MediaFoundation)
    );

    // Keep answering heartbeats while withholding video to isolate the video timeout.
    wait_for("keyframe request after the stall", || {
        let request = read_frame(&mut stream).unwrap().unwrap();
        match request.msg_type {
            MessageType::Heartbeat => {
                write_frame(&mut stream, &request).unwrap();
                None
            }
            MessageType::ControlJson => {
                assert_eq!(
                    serde_json::from_slice::<ClientControl>(&request.payload).unwrap(),
                    ClientControl::RequestKeyframe
                );
                Some(())
            }
            other => panic!("unexpected request: {other:?}"),
        }
    });
    assert!(sent_at.elapsed() >= Duration::from_millis(2500));
    let snapshot = receiver.snapshot();
    assert_eq!(
        snapshot.telemetry.connection_state,
        ConnectionState::Connected
    );
    assert!(snapshot.preview.is_none());
    assert!(snapshot.telemetry.decoder_backend.is_none());

    let mut idr = frames[1].clone();
    idr.timestamp_ms = 3000;
    write_frame(&mut stream, &idr).unwrap();
    let preview = wait_for("decoded IDR after the stall", || {
        receiver.snapshot().preview
    });
    assert_eq!(preview.timestamp_ms, idr.timestamp_ms);
    assert_eq!(
        receiver.snapshot().telemetry.decoder_backend,
        Some(DecoderBackend::MediaFoundation)
    );
}

#[test]
fn loopback_decodes_reconfigures_and_reconnects_without_losing_unity_capture() {
    let initial = encode(INITIAL);
    let changed = encode(CHANGED);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let ignore_heartbeats = AtomicBool::new(false);
    let mock = MockUnityCapture::new();
    let sink = UnityCaptureSink::new(mock.slot).unwrap();
    let receiver = Receiver::start(Some(Box::new(sink)), true);
    let (pings, observed_ping) = mpsc::channel();
    let (closed, observed_close) = mpsc::channel();
    let exit = AtomicBool::new(false);

    thread::scope(|scope| {
        scope.spawn(|| {
            listener.set_nonblocking(true).unwrap();
            for reconnect in [false, true] {
                let stream = loop {
                    if exit.load(Ordering::Relaxed) {
                        return;
                    }
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(STEP)
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                serve(
                    stream,
                    &initial,
                    &changed,
                    &ignore_heartbeats,
                    &exit,
                    &pings,
                    reconnect,
                );
                if !reconnect {
                    let _ = closed.send(Instant::now());
                }
            }
        });
        // Always terminate the scoped server if an assertion fails.
        let _stop = Stop(&exit);
        let (size, pixels) = mock.receive();
        assert_eq!(size, (1280, 720));
        assert_eq!(
            pixels,
            bottom_up_standby(size, StandbyState::WaitingForPhone)
        );

        receiver.connect(ConnectionTarget::Manual(endpoint));
        let preview = wait_for("first decoded frame", || receiver.snapshot().preview);
        assert_eq!((preview.width, preview.height), INITIAL);
        assert_eq!(receiver.snapshot().telemetry.battery_pct, Some(84));
        assert_frame_reaches_webcam(&receiver, &mock, INITIAL);
        let _ = observed_ping
            .recv_timeout(Duration::from_secs(3))
            .expect("no heartbeat");

        receiver.set_transform(FrameTransform {
            mirror_h: true,
            rotation: Rotation::Deg90,
            ..Default::default()
        });
        receiver.send_control(ClientControl::SetFormat {
            width: CHANGED.0,
            height: CHANGED.1,
            fps: 30,
            bitrate_kbps: 4000,
        });
        let rotated = (CHANGED.1, CHANGED.0);
        wait_for("decoded frame at the new resolution", || {
            receiver
                .snapshot()
                .preview
                .filter(|frame| (frame.width, frame.height) == rotated)
        });
        wait_for("portrait padded into the landscape webcam canvas", || {
            let (size, rgba) = mock.receive();
            (size == CHANGED
                && rgba[..4] == [0, 0, 0, 255]
                && rgba
                    .chunks_exact(4)
                    .any(|pixel| pixel[0].abs_diff(pixel[2]) > 20))
            .then_some(())
        });
        receiver.set_portrait_passthrough(true);
        assert_frame_reaches_webcam(&receiver, &mock, rotated);
        let snapshot = wait_for("frame-rate and webcam telemetry", || {
            mock.receive();
            let snapshot = receiver.snapshot();
            (snapshot.telemetry.actual_fps > 0.0 && snapshot.telemetry.vcam_consumer_connected)
                .then_some(snapshot)
        });
        assert!(snapshot.telemetry.bitrate_mbps > 0.0);
        assert!(snapshot.telemetry.latency_ms.is_some());
        assert!(snapshot.telemetry.decoder_backend.is_some());

        while observed_ping.try_recv().is_ok() {}
        ignore_heartbeats.store(true, Ordering::Relaxed);
        let missed_at = observed_ping
            .recv_timeout(Duration::from_secs(2))
            .expect("no heartbeat to drop");
        let detected_at = observed_close
            .recv_timeout(Duration::from_secs(9))
            .expect("heartbeat timeout did not close the peer");
        assert!(detected_at.duration_since(missed_at) < Duration::from_secs(9));
        wait_for("reconnecting state", || {
            (receiver.snapshot().telemetry.connection_state == ConnectionState::Reconnecting)
                .then_some(())
        });
        let (_size, pixels) = mock.receive();
        let expected = bottom_up_standby(rotated, StandbyState::Reconnecting);
        if pixels != expected {
            assert_eq!(mock.receive().1, expected);
        }
        let rotated_initial = (INITIAL.1, INITIAL.0);
        wait_for("decoded frame after reconnect", || {
            receiver
                .snapshot()
                .preview
                .filter(|frame| (frame.width, frame.height) == rotated_initial)
        });
        assert_frame_reaches_webcam(&receiver, &mock, rotated_initial);
        receiver.disconnect();
        wait_for("explicit disconnect", || {
            (receiver.snapshot().telemetry.connection_state == ConnectionState::Disconnected)
                .then_some(())
        });
    });
}

struct Stop<'a>(&'a AtomicBool);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn assert_frame_reaches_webcam(
    receiver: &Receiver,
    mock: &MockUnityCapture,
    expected_size: (u32, u32),
) {
    wait_for(
        "matching top-down preview and bottom-up webcam pixels",
        || {
            let before = receiver.snapshot().preview;
            let (size, pixels) = mock.receive();
            let after = receiver.snapshot().preview;
            if size != expected_size {
                return None;
            }
            [before, after]
                .into_iter()
                .flatten()
                .any(|frame| {
                    let stride = size.0 as usize * 4;
                    (frame.width, frame.height) == size
                        && pixels
                            .chunks_exact(stride)
                            .eq(frame.rgba.chunks_exact(stride).rev())
                })
                .then_some(())
        },
    );
}

fn bottom_up_standby((width, height): (u32, u32), state: StandbyState) -> Vec<u8> {
    standby_frame(width, height, state)
        .unwrap()
        .chunks_exact(width as usize * 4)
        .rev()
        .flatten()
        .copied()
        .collect()
}

fn control(stream: &mut TcpStream, msg: ServerControl) -> std::io::Result<()> {
    write_frame(
        stream,
        &Frame {
            msg_type: MessageType::ControlJson,
            timestamp_ms: 0,
            payload: serde_json::to_vec(&msg).unwrap(),
        },
    )
    .map_err(std::io::Error::other)
}

fn capabilities(stream: &mut TcpStream, (width, height): (u32, u32)) -> std::io::Result<()> {
    control(
        stream,
        ServerControl::Capabilities {
            cameras: vec![],
            active_camera_id: "0".into(),
            width,
            height,
            fps: 30,
            bitrate_kbps: 4000,
            battery_pct: 84,
            output_rotation: None,
            microphone: false,
        },
    )
}

fn serve(
    stream: TcpStream,
    initial: &[Frame],
    changed: &[Frame],
    ignore_heartbeats: &AtomicBool,
    exit: &AtomicBool,
    pings: &mpsc::Sender<Instant>,
    reconnect: bool,
) {
    stream.set_nonblocking(false).unwrap();
    stream.set_nodelay(true).unwrap();
    stream
        .set_write_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    let writer = Mutex::new(stream.try_clone().unwrap());
    let ready = AtomicBool::new(false);
    let reconfigure = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            let mut reader = &stream;
            while let Ok(Some(frame)) = read_frame(&mut reader) {
                if frame.msg_type == MessageType::Heartbeat {
                    let _ = pings.send(Instant::now());
                    if (reconnect || !ignore_heartbeats.load(Ordering::Relaxed))
                        && write_frame(&mut *writer.lock().unwrap(), &frame).is_err()
                    {
                        break;
                    }
                } else if frame.msg_type == MessageType::ControlJson {
                    match serde_json::from_slice::<ClientControl>(&frame.payload).unwrap() {
                        ClientControl::GetCapabilities => {
                            if capabilities(&mut writer.lock().unwrap(), INITIAL).is_err() {
                                break;
                            }
                            ready.store(true, Ordering::Relaxed);
                        }
                        ClientControl::SetFormat { width, height, .. } => {
                            assert_eq!((width, height), CHANGED);
                            reconfigure.store(true, Ordering::Relaxed);
                        }
                        _ => {}
                    }
                }
            }
            done.store(true, Ordering::Relaxed);
        });
        let mut slot = 0;
        let mut sequence = u32::MAX - 150;
        let mut frames = initial;
        while !done.load(Ordering::Relaxed) && !exit.load(Ordering::Relaxed) {
            if ready.load(Ordering::Relaxed)
                && (reconnect || !ignore_heartbeats.load(Ordering::Relaxed))
            {
                let mut wire = writer.lock().unwrap();
                if reconfigure.swap(false, Ordering::Relaxed) {
                    if capabilities(&mut wire, CHANGED).is_err() {
                        break;
                    }
                    frames = changed;
                    slot = 0;
                }
                if slot == 0 {
                    if write_frame(&mut *wire, &frames[0]).is_err() {
                        break;
                    }
                    slot = 1;
                }
                let mut frame = frames[slot].clone();
                frame.timestamp_ms = sequence;
                sequence = sequence.wrapping_add(33);
                if write_frame(&mut *wire, &frame).is_err() {
                    break;
                }
                slot = (slot + 1) % frames.len();
            }
            thread::sleep(STEP);
        }
        let _ = stream.shutdown(Shutdown::Both);
    });
}

fn encode((width, height): (u32, u32)) -> Vec<Frame> {
    let encoded = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={width}x{height}:rate=30"),
            "-frames:v",
            "12",
            "-c:v",
            "libx264",
            "-profile:v",
            "baseline",
            "-tune",
            "zerolatency",
            "-x264-params",
            "aud=1",
            "-f",
            "h264",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(
        encoded.status.success(),
        "{}",
        String::from_utf8_lossy(&encoded.stderr)
    );
    let mut starts: Vec<_> = encoded
        .stdout
        .windows(5)
        .enumerate()
        .filter_map(|(position, bytes)| (bytes == [0, 0, 0, 1, 9]).then_some(position))
        .collect();
    assert_eq!(starts.len(), 12);
    starts.push(encoded.stdout.len());
    let picture = encoded
        .stdout
        .windows(4)
        .position(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 31 == 5)
        .unwrap();
    let picture = if encoded.stdout[picture - 1] == 0 {
        picture - 1
    } else {
        picture
    };
    let mut frames = vec![Frame {
        msg_type: MessageType::H264Config,
        timestamp_ms: 0,
        payload: encoded.stdout[..picture].to_vec(),
    }];
    starts[0] = picture;
    frames.extend(starts.windows(2).enumerate().map(|(index, unit)| Frame {
        msg_type: if index == 0 {
            MessageType::H264Keyframe
        } else {
            MessageType::H264Delta
        },
        timestamp_ms: 0,
        payload: encoded.stdout[unit[0]..unit[1]].to_vec(),
    }));
    frames
}

struct MockUnityCapture {
    slot: u8,
    mutex: OwnedHandle,
    want: OwnedHandle,
    sent: OwnedHandle,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    _mapping: OwnedHandle,
}

impl MockUnityCapture {
    fn new() -> Self {
        let name = |kind, slot| {
            format!("UnityCapture_{kind}{}", char::from(b'0' + slot))
                .encode_utf16()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let handle = |raw: HANDLE| {
            assert!(!raw.is_null(), "{}", std::io::Error::last_os_error());
            unsafe { OwnedHandle::from_raw_handle(raw) }
        };
        unsafe {
            let (slot, mutex) = (20..=74)
                .find_map(|slot| {
                    let raw = CreateMutexW(null(), 1, name("Mutx", slot).as_ptr());
                    let in_use = GetLastError() == ERROR_ALREADY_EXISTS;
                    let mutex = handle(raw);
                    (!in_use).then_some((slot, mutex))
                })
                .expect("no UnityCapture test slot is available");
            let want = handle(CreateEventW(null(), 0, 0, name("Want", slot).as_ptr()));
            let sent = handle(CreateEventW(null(), 0, 0, name("Sent", slot).as_ptr()));
            let mapping = handle(CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null(),
                PAGE_READWRITE,
                0,
                MAPPING_SIZE,
                name("Data", slot).as_ptr(),
            ));
            let view = MapViewOfFile(
                mapping.as_raw_handle(),
                FILE_MAP_WRITE,
                0,
                0,
                MAPPING_SIZE as usize,
            );
            assert!(!view.Value.is_null());
            view.Value.cast::<u32>().write(MAPPING_SIZE - 36);
            assert_ne!(ReleaseMutex(mutex.as_raw_handle()), 0);
            Self {
                slot,
                mutex,
                want,
                sent,
                view,
                _mapping: mapping,
            }
        }
    }

    fn receive(&self) -> ((u32, u32), Vec<u8>) {
        unsafe {
            assert_ne!(SetEvent(self.want.as_raw_handle()), 0);
            assert_eq!(
                WaitForSingleObject(self.sent.as_raw_handle(), 2000),
                WAIT_OBJECT_0
            );
            assert_eq!(
                WaitForSingleObject(self.mutex.as_raw_handle(), 2000),
                WAIT_OBJECT_0
            );
            let header = slice::from_raw_parts(self.view.Value.cast::<u32>(), 8);
            let (width, height) = (header[1], header[2]);
            let pixels = slice::from_raw_parts(
                self.view.Value.cast::<u8>().add(32),
                (width * height * 4) as usize,
            )
            .to_vec();
            assert_eq!(header[3], width);
            assert_eq!(header[4], 0);
            assert_ne!(ReleaseMutex(self.mutex.as_raw_handle()), 0);
            ((width, height), pixels)
        }
    }
}

impl Drop for MockUnityCapture {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.view);
        }
    }
}
