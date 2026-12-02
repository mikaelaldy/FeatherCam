use super::*;
use crate::decoder::AutoDecoder;

#[test]
fn decodes_live_h264_with_sender_timestamps_and_reconfigures() {
    let mut decoder = FfmpegDecoder::new(64, 48).unwrap();
    let encoded = encode(64, 48);
    decode_first_two(&mut decoder, &encoded, 64, 48);

    assert!(matches!(
        decoder.reconfigure(0, 48),
        Err(DecoderError::InvalidDimensions { .. })
    ));
    decoder.reconfigure(96, 64).unwrap();
    assert!(decoder.try_recv_frame().unwrap().is_none());
    decode_first_two(&mut decoder, &encode(96, 64), 96, 64);
}

#[cfg(windows)]
#[test]
fn falls_back_when_ffmpeg_rejects_a_hardware_accelerator() {
    let mut decoder = FfmpegDecoder::start(64, 48, "invalid-test-accelerator", Vec::new()).unwrap();
    assert_eq!(decoder.backend(), DecoderBackend::D3d11va);
    let encoded = encode(64, 48);
    decode_first_two(&mut decoder, &encoded, 64, 48);
    assert_eq!(decoder.backend(), DecoderBackend::Cpu);

    decoder.reconfigure(64, 48).unwrap();
    assert_eq!(decoder.backend(), DecoderBackend::Cpu);
}

#[cfg(windows)]
#[test]
fn replays_codec_config_and_keyframe_after_early_hardware_exit() {
    let mut decoder = FfmpegDecoder::new(64, 48).unwrap();
    let encoded = encode(64, 48);
    let units = access_units(&encoded);
    push_first_unit(&mut decoder, units[0]);
    // FFmpeg's Annex-B parser holds the first picture until it sees the next access unit.
    // On machines with a working D3D11VA GPU, force an early hardware exit; on headless VMs
    // without D3D11VA, push_first_unit may already have triggered the real fallback to CPU.
    if decoder.backend() == DecoderBackend::D3d11va {
        let process = decoder.process.as_mut().unwrap();
        let _ = process.child.kill();
        process.child.wait().unwrap();
    }
    assert!(
        decoder
            .recv_frame_timeout(Duration::from_millis(250))
            .unwrap()
            .is_none()
    );
    assert_eq!(decoder.backend(), DecoderBackend::Cpu);

    decoder.push_nal(units[1], 11).unwrap();
    assert_eq!(next_frame(&mut decoder).timestamp_ms, u32::MAX);
}

#[test]
fn auto_decoder_uses_ffmpeg_if_native_initialization_fails() {
    let mut decoder = AutoDecoder::with_native(64, 48, || {
        Err(DecoderError::MediaFoundation(
            "test: initialization failed".into(),
        ))
    })
    .unwrap();
    decode_first_two(&mut decoder, &encode(64, 48), 64, 48);
    assert_ne!(decoder.backend(), DecoderBackend::MediaFoundation);
}

#[test]
fn auto_decoder_replays_config_and_idr_after_native_first_picture_error() {
    let mut decoder =
        AutoDecoder::with_native(64, 48, || Ok(Box::new(RejectFirstPicture))).unwrap();
    assert_eq!(decoder.backend(), DecoderBackend::MediaFoundation);
    decode_first_two(&mut decoder, &encode(64, 48), 64, 48);
    assert_ne!(decoder.backend(), DecoderBackend::MediaFoundation);
}

struct RejectFirstPicture;

impl FrameDecoder for RejectFirstPicture {
    fn push_nal(&mut self, bytes: &[u8], _: u32) -> Result<(), DecoderError> {
        if has_coded_picture(bytes) {
            return Err(DecoderError::MediaFoundation(
                "test: first picture failed".into(),
            ));
        }
        Ok(())
    }

    fn try_recv_frame(&mut self) -> Result<Option<DecodedFrame>, DecoderError> {
        Ok(None)
    }

    fn recv_frame_timeout(&mut self, _: Duration) -> Result<Option<DecodedFrame>, DecoderError> {
        Ok(None)
    }

    fn reconfigure(&mut self, _: u32, _: u32) -> Result<(), DecoderError> {
        Ok(())
    }

    fn backend(&self) -> DecoderBackend {
        DecoderBackend::MediaFoundation
    }
}

fn decode_first_two(decoder: &mut impl FrameDecoder, encoded: &[u8], width: u32, height: u32) {
    let units = access_units(encoded);
    push_first_unit(decoder, units[0]);
    decoder.push_nal(units[1], 11).unwrap();
    let first = next_frame(decoder);
    assert_eq!(
        (first.width, first.height, first.timestamp_ms),
        (width, height, u32::MAX)
    );
    assert_eq!(first.rgba.len(), (width * height * 4) as usize);
    assert!(first.rgba.chunks_exact(4).all(|pixel| pixel[3] == 255));
    assert!(first.rgba.chunks_exact(4).any(|pixel| pixel[0] != pixel[2]));

    decoder.push_nal(units[2], 44).unwrap();
    assert_eq!(next_frame(decoder).timestamp_ms, 11);
}

fn next_frame(decoder: &mut impl FrameDecoder) -> DecodedFrame {
    decoder
        .recv_frame_timeout(Duration::from_secs(5))
        .unwrap()
        .expect("FFmpeg produced no frame while stdin was open")
}

fn push_first_unit(decoder: &mut impl FrameDecoder, bytes: &[u8]) {
    let picture = bytes
        .windows(4)
        .position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 5)
        .unwrap();
    let picture = if bytes[picture - 1] == 0 {
        picture - 1
    } else {
        picture
    };
    decoder.push_nal(&bytes[..picture], 1234).unwrap();
    decoder.push_nal(&bytes[picture..], u32::MAX).unwrap();
}

fn access_units(bytes: &[u8]) -> Vec<&[u8]> {
    let mut starts: Vec<_> = bytes
        .windows(5)
        .enumerate()
        .filter_map(|(i, w)| (w == [0, 0, 0, 1, 9]).then_some(i))
        .collect();
    assert_eq!(starts.len(), 8);
    starts.push(bytes.len());
    starts
        .windows(2)
        .map(|pair| &bytes[pair[0]..pair[1]])
        .collect()
}

fn encode(width: u32, height: u32) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size={width}x{height}:rate=30"),
            "-frames:v",
            "8",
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
        .expect("FFmpeg with libx264 is required for this test");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}
