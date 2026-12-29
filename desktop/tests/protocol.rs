use feathercam_desktop::protocol::{
    CameraCapability, ClientControl, Frame, MAX_PAYLOAD_LEN, MessageType, ProtocolError,
    ServerControl, read_frame, write_frame,
};
use serde_json::{Value, json};
use std::io::{self, Read, Write};

#[test]
fn frames_use_the_nine_byte_big_endian_envelope() {
    let frame = Frame {
        msg_type: MessageType::H264Keyframe,
        timestamp_ms: 0xff02_0304,
        payload: vec![0, 0, 1, 0x65],
    };
    let mut encoded = Vec::new();
    write_frame(&mut encoded, &frame).unwrap();
    assert_eq!(encoded, [2, 0, 0, 0, 4, 0xff, 2, 3, 4, 0, 0, 1, 0x65]);
    assert_eq!(read_frame(&mut encoded.as_slice()).unwrap(), Some(frame));
}

#[test]
fn fragmented_stream_handles_all_types_and_clean_eof() {
    let types = [
        MessageType::H264Config,
        MessageType::H264Keyframe,
        MessageType::H264Delta,
        MessageType::ControlJson,
        MessageType::Heartbeat,
        MessageType::AudioPcm,
    ];
    let frames: Vec<_> = types
        .into_iter()
        .enumerate()
        .map(|(i, msg_type)| Frame {
            msg_type,
            timestamp_ms: (u32::MAX - 1).wrapping_add(i as u32),
            payload: vec![0x78; i + 1],
        })
        .collect();
    let mut encoded = Fragmented(Vec::new());
    for frame in &frames {
        write_frame(&mut encoded, frame).unwrap();
    }

    let mut stream = Fragmented(encoded.0.as_slice());
    for frame in frames {
        assert_eq!(read_frame(&mut stream).unwrap(), Some(frame));
    }
    assert_eq!(read_frame(&mut stream).unwrap(), None);
}

#[test]
fn distinguishes_truncation_and_unknown_types() {
    assert!(matches!(
        read_frame(&mut &[1, 0][..]),
        Err(ProtocolError::Truncated("header"))
    ));
    assert!(matches!(
        read_frame(&mut &[2, 0, 0, 0, 2, 0, 0, 0, 0, 42][..]),
        Err(ProtocolError::Truncated("payload"))
    ));
    assert!(matches!(
        read_frame(&mut &[0xff, 0, 0, 0, 1, 0, 0, 0, 0][..]),
        Err(ProtocolError::InvalidMessageType(0xff))
    ));
}

#[test]
fn rejects_oversize_before_reading_or_writing_payload() {
    let length = MAX_PAYLOAD_LEN + 1;
    let mut encoded = vec![3];
    encoded.extend_from_slice(&(length as u32).to_be_bytes());
    encoded.extend_from_slice(&[0; 4]);
    assert!(
        matches!(read_frame(&mut encoded.as_slice()), Err(ProtocolError::PayloadTooLarge { length: got }) if got == length)
    );

    let mut frame = Frame {
        msg_type: MessageType::H264Delta,
        timestamp_ms: 0,
        payload: vec![0; length],
    };
    let mut output = Vec::new();
    assert!(
        matches!(write_frame(&mut output, &frame), Err(ProtocolError::PayloadTooLarge { length: got }) if got == length)
    );
    assert!(output.is_empty());

    frame.payload.pop();
    write_frame(&mut output, &frame).unwrap();
    assert_eq!(read_frame(&mut output.as_slice()).unwrap(), Some(frame));
}

#[test]
fn client_controls_match_the_wire_schema() {
    let commands = [
        (
            ClientControl::GetCapabilities,
            json!({"op": "get_capabilities"}),
        ),
        (
            ClientControl::SetCamera {
                camera_id: "0".into(),
            },
            json!({"op": "set_camera", "camera_id": "0"}),
        ),
        (
            ClientControl::SetFormat {
                width: 1920,
                height: 1080,
                fps: 30,
                bitrate_kbps: 6000,
            },
            json!({"op": "set_format", "width": 1920, "height": 1080, "fps": 30, "bitrate_kbps": 6000}),
        ),
        (
            ClientControl::SetControl {
                af_lock: Some(true),
                ae_lock: Some(false),
                ev_comp: Some(-2),
                zoom: Some(1.5),
                torch: Some(false),
            },
            json!({"op": "set_control", "af_lock": true, "ae_lock": false, "ev_comp": -2, "zoom": 1.5, "torch": false}),
        ),
        (
            ClientControl::SetControl {
                af_lock: None,
                ae_lock: None,
                ev_comp: None,
                zoom: None,
                torch: None,
            },
            json!({"op": "set_control"}),
        ),
        (
            ClientControl::RequestKeyframe,
            json!({"op": "request_keyframe"}),
        ),
        (
            ClientControl::SetBlackout { enabled: true },
            json!({"op": "set_blackout", "enabled": true}),
        ),
        (
            ClientControl::SetMicrophone { enabled: true },
            json!({"op": "set_microphone", "enabled": true}),
        ),
    ];
    for (control, wire) in commands {
        assert_eq!(
            serde_json::from_value::<ClientControl>(wire.clone()).unwrap(),
            control
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&control.to_json().unwrap()).unwrap(),
            wire
        );
    }
}

#[test]
fn server_controls_match_the_wire_schema() {
    let wire = json!({
        "op": "capabilities", "active_camera_id": "0", "width": 1280, "height": 720,
        "fps": 60, "bitrate_kbps": 5000, "battery_pct": 84, "microphone": false,
        "cameras": [{"id": "0", "facing": "back", "label": "Back Wide", "max_zoom": 8.0, "has_torch": true}]
    });
    let capabilities: ServerControl = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(
        capabilities,
        ServerControl::Capabilities {
            cameras: vec![CameraCapability {
                id: "0".into(),
                facing: "back".into(),
                label: "Back Wide".into(),
                max_zoom: 8.0,
                has_torch: true,
                has_focus_lock: None,
                has_exposure_lock: None,
                exposure_range: None,
                supported_formats: None,
            }],
            active_camera_id: "0".into(),
            width: 1280,
            height: 720,
            fps: 60,
            bitrate_kbps: 5000,
            battery_pct: 84,
            output_rotation: None,
            microphone: false,
        }
    );
    assert_eq!(serde_json::to_value(capabilities).unwrap(), wire);

    let mut extended = wire;
    extended["output_rotation"] = json!(90);
    extended["microphone"] = json!(true);
    extended["cameras"][0]["has_focus_lock"] = json!(false);
    extended["cameras"][0]["exposure_range"] = json!([-3, 3]);
    let capabilities: ServerControl = serde_json::from_value(extended.clone()).unwrap();
    assert_eq!(serde_json::to_value(capabilities).unwrap(), extended);

    let mut legacy = extended.clone();
    legacy.as_object_mut().unwrap().remove("microphone");
    let capabilities: ServerControl = serde_json::from_value(legacy).unwrap();
    assert!(matches!(
        capabilities,
        ServerControl::Capabilities {
            microphone: false,
            ..
        }
    ));

    let wire = json!({"op": "microphone_status", "enabled": true});
    assert_eq!(
        serde_json::from_value::<ServerControl>(wire.clone()).unwrap(),
        ServerControl::MicrophoneStatus {
            enabled: true,
            message: None
        }
    );
    assert_eq!(
        serde_json::to_value(ServerControl::MicrophoneStatus {
            enabled: false,
            message: Some("Allow microphone access".into()),
        })
        .unwrap(),
        json!({
            "op": "microphone_status",
            "enabled": false,
            "message": "Allow microphone access"
        })
    );

    let wire = r#"{"op":"status","ok":false,"message":"Torch unavailable"}"#;
    let status = ServerControl::from_json(wire.as_bytes()).unwrap();
    assert_eq!(
        status,
        ServerControl::Status {
            ok: false,
            message: "Torch unavailable".into()
        }
    );
    assert_eq!(
        serde_json::to_value(status).unwrap(),
        serde_json::from_str::<Value>(wire).unwrap()
    );
}

struct Fragmented<T>(T);

impl<T: Read> Read for Fragmented<T> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let len = bytes.len().min(1);
        self.0.read(&mut bytes[..len])
    }
}

impl<T: Write> Write for Fragmented<T> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(&bytes[..bytes.len().min(2)])
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
