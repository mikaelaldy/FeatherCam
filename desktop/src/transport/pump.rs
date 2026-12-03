use super::{ConnectionState, Shared, queue::Packet};
use crate::{
    decoder::{AutoDecoder, DecodedFrame, DecoderError, FrameDecoder},
    vcam::{
        FrameTransform, VirtualCameraSink,
        standby::{StandbyState, standby_frame},
    },
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const STANDBY_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);
const VIDEO_POLL: Duration = Duration::from_millis(2);
const VIDEO_TIMEOUT: Duration = Duration::from_millis(2500);

pub(super) fn run(
    shared: &Mutex<Shared>,
    stopping: &AtomicBool,
    mut sink: Option<Box<dyn VirtualCameraSink>>,
) {
    let mut video = Video::default();
    let mut output_size = (1280, 720);
    let mut standby = None;
    let mut next_standby = Instant::now();
    while !stopping.load(Ordering::Relaxed) {
        let now = Instant::now();
        let (state, session, revision, size) = {
            let shared = shared.lock().unwrap();
            (
                shared.snapshot.telemetry.connection_state,
                shared.snapshot.session_id,
                shared.queue.reconfigure_revision,
                shared
                    .snapshot
                    .capabilities
                    .as_ref()
                    .map(|info| (info.width, info.height)),
            )
        };
        if video.session != session {
            video = Video {
                session,
                ..Video::default()
            };
        }
        let produced_frame = if let (ConnectionState::Connected, Some(size)) = (state, size) {
            video.pump(shared, &mut sink, revision, size, &mut output_size, now)
        } else {
            false
        };

        let (live, queued) = {
            let mut shared = shared.lock().unwrap();
            if shared.snapshot.telemetry.connection_state == ConnectionState::Connected
                && shared
                    .frame_published_at
                    .is_some_and(|last| last.elapsed() >= VIDEO_TIMEOUT)
            {
                tracing::info!("Video stalled. Waiting for a new keyframe");
                shared.clear_video();
                shared.snapshot.telemetry.decoder_backend = None;
                shared.queue.wait_for_keyframe(Instant::now());
            }
            shared.snapshot.telemetry.dropped_frames = shared.queue.dropped_frames;
            (shared.snapshot.preview.is_some(), !shared.queue.is_empty())
        };
        if !live && now >= next_standby {
            let card = match state {
                ConnectionState::Connecting | ConnectionState::Reconnecting => {
                    StandbyState::Reconnecting
                }
                _ => StandbyState::WaitingForPhone,
            };
            if sink.is_some() {
                let (width, height) = output_size;
                if standby
                    .as_ref()
                    .is_none_or(|(key, _)| *key != (card, width, height))
                {
                    standby = standby_frame(width, height, card)
                        .ok()
                        .map(|pixels| ((card, width, height), pixels));
                }
                if let Some((_, pixels)) = &standby {
                    publish_webcam(shared, &mut sink, width, height, || pixels);
                }
            }
            next_standby = now + STANDBY_INTERVAL;
        }
        let delay = if state == ConnectionState::Connected {
            let ready_to_decode =
                size.is_some() && video.retry_at.is_none_or(|deadline| now >= deadline);
            if produced_frame || (queued && ready_to_decode) {
                continue;
            }
            VIDEO_POLL
        } else {
            next_standby.saturating_duration_since(Instant::now())
        };
        thread::sleep(delay);
    }
}

#[derive(Default)]
struct Video {
    session: u64,
    revision: Option<u64>,
    decoder: Option<AutoDecoder>,
    pending: VecDeque<(u32, Instant)>,
    replay_config: bool,
    clock: Option<SenderClock>,
    metrics: Option<Metrics>,
    retry_at: Option<Instant>,
    webcam_canvas: Vec<u8>,
}

impl Video {
    fn pump(
        &mut self,
        shared: &Mutex<Shared>,
        sink: &mut Option<Box<dyn VirtualCameraSink>>,
        revision: u64,
        size: (u32, u32),
        output_size: &mut (u32, u32),
        now: Instant,
    ) -> bool {
        if self.retry_at.is_some_and(|deadline| now < deadline) {
            return false;
        }
        if self.metrics.is_none() {
            self.metrics = Some(Metrics {
                start: now,
                frames: 0,
                bytes: 0,
            });
        }
        let produced_frame = match self.decode(shared, revision, size) {
            Ok(Some(frame)) => {
                self.publish(shared, sink, revision, frame, output_size);
                true
            }
            Ok(None) => false,
            Err(error) => {
                self.handle_decode_error(shared, revision, error, now);
                return false;
            }
        };
        let metrics = self.metrics.as_mut().unwrap();
        let elapsed = now.saturating_duration_since(metrics.start);
        if elapsed >= Duration::from_secs(1) {
            let mut shared = shared.lock().unwrap();
            if shared.snapshot.session_id != self.session {
                return produced_frame;
            }
            let bytes = shared.bytes_received;
            let seconds = elapsed.as_secs_f32();
            let live = shared.snapshot.preview.is_some();
            let telemetry = &mut shared.snapshot.telemetry;
            telemetry.actual_fps = if live {
                metrics.frames as f32 / seconds
            } else {
                0.0
            };
            telemetry.bitrate_mbps =
                bytes.saturating_sub(metrics.bytes) as f32 * 8.0 / 1_000_000.0 / seconds;
            *metrics = Metrics {
                start: now,
                frames: 0,
                bytes,
            };
        }
        produced_frame
    }

    fn handle_decode_error(
        &mut self,
        shared: &Mutex<Shared>,
        revision: u64,
        error: DecoderError,
        now: Instant,
    ) {
        let needs_keyframe = matches!(error, DecoderError::KeyframeRequired);
        let severe = !needs_keyframe && !matches!(error, DecoderError::InputFull);
        if needs_keyframe {
            self.pending.clear();
            self.replay_config = true;
        } else if severe {
            self.decoder = None;
            self.retry_at = Some(now + Duration::from_secs(1));
        }
        let mut shared = shared.lock().unwrap();
        if shared.snapshot.session_id != self.session
            || shared.queue.reconfigure_revision != revision
        {
            return;
        }
        if needs_keyframe {
            shared.queue.wait_for_keyframe(now);
        } else {
            shared.queue.reset(now);
        }
        if severe {
            let message = error.to_string();
            if shared.decoder_error.as_ref() != Some(&message) {
                tracing::warn!(%error, "Video decoder failed");
            }
            shared.decoder_error = Some(message);
            shared.snapshot.telemetry.decoder_backend = None;
        }
    }

    fn decode(
        &mut self,
        shared: &Mutex<Shared>,
        revision: u64,
        (width, height): (u32, u32),
    ) -> Result<Option<DecodedFrame>, DecoderError> {
        let restarting = self.revision != Some(revision) || self.decoder.is_none();
        let (packet, config) = {
            let mut shared = shared.lock().unwrap();
            if shared.snapshot.session_id != self.session
                || shared.queue.reconfigure_revision != revision
            {
                return Ok(None);
            }
            let packet = shared.queue.pop();
            let config = if packet.is_some() && (restarting || self.replay_config) {
                self.replay_config = false;
                shared.queue.config.clone()
            } else {
                None
            };
            (packet, config)
        };
        if restarting {
            if packet.is_none() {
                return Ok(None);
            }
            match &mut self.decoder {
                Some(decoder) => decoder.reconfigure(width, height)?,
                None => self.decoder = Some(AutoDecoder::new(width, height)?),
            }
            self.pending.clear();
            self.clock = None;
            self.revision = Some(revision);
        }
        let decoder = self.decoder.as_mut().unwrap();
        if let Some(config) = config {
            decoder.push_nal(&config.payload, config.timestamp_ms)?;
        }
        if let Some(Packet { frame, received_at }) = packet {
            decoder.push_nal(&frame.payload, frame.timestamp_ms)?;
            if self.pending.len() == 256 {
                self.pending.pop_front();
            }
            self.pending.push_back((frame.timestamp_ms, received_at));
        }
        decoder.try_recv_frame()
    }

    fn publish(
        &mut self,
        shared: &Mutex<Shared>,
        sink: &mut Option<Box<dyn VirtualCameraSink>>,
        revision: u64,
        mut frame: DecodedFrame,
        output_size: &mut (u32, u32),
    ) {
        let (mut transform, portrait_passthrough) = {
            let state = shared.lock().unwrap();
            let mut transform = state.transform;
            if state.auto_orientation
                && let Some(rotation) = state
                    .snapshot
                    .capabilities
                    .as_ref()
                    .and_then(|info| info.suggested_rotation())
            {
                transform.rotation = rotation;
            }
            (transform, state.portrait_passthrough)
        };
        transform.bottom_up = false;
        if transform != FrameTransform::default() {
            let mut pixels = vec![0; frame.rgba.len()];
            if let Err(error) = transform.apply(frame.width, frame.height, &frame.rgba, &mut pixels)
            {
                shared.lock().unwrap().decoder_error = Some(error.to_string());
                return;
            }
            (frame.width, frame.height) = transform.output_dimensions(frame.width, frame.height);
            frame.rgba = pixels;
        }
        let received = self
            .pending
            .iter()
            .position(|(pts, _)| *pts == frame.timestamp_ms)
            .and_then(|index| self.pending.drain(..=index).last())
            .map(|(_, received)| received);
        let frame = Arc::new(frame);
        {
            let mut shared = shared.lock().unwrap();
            if shared.snapshot.session_id != self.session
                || shared.queue.reconfigure_revision != revision
            {
                return;
            }
            let now = Instant::now();
            shared.snapshot.telemetry.latency_ms = received.map(|received| {
                let clock = self.clock.get_or_insert(SenderClock {
                    timestamp: frame.timestamp_ms,
                    first_received: received,
                    minimum: 0,
                });
                clock.estimate(frame.timestamp_ms, received, now, shared.rtt)
            });
            shared.snapshot.preview = Some(Arc::clone(&frame));
            shared.frame_published_at = Some(now);
            let backend = self.decoder.as_ref().map(FrameDecoder::backend);
            if shared.snapshot.telemetry.decoder_backend != backend {
                tracing::info!(?backend, "Video decoder active");
                shared.snapshot.telemetry.decoder_backend = backend;
            }
            shared.decoder_error = None;
        }
        self.metrics.as_mut().unwrap().frames += 1;
        let portrait_fit = frame.width < frame.height && !portrait_passthrough;
        *output_size = if portrait_fit {
            (frame.height, frame.width)
        } else {
            (frame.width, frame.height)
        };
        let frame = frame.as_ref();
        let canvas = &mut self.webcam_canvas;
        publish_webcam(shared, sink, output_size.0, output_size.1, move || {
            if portrait_fit {
                fit_portrait_canvas(frame, canvas);
                canvas.as_slice()
            } else {
                frame.rgba.as_slice()
            }
        });
    }
}

// Preserve the complete portrait frame inside a landscape webcam canvas.
fn fit_portrait_canvas(frame: &DecodedFrame, canvas: &mut Vec<u8>) {
    let (source_width, source_height) = (frame.width as usize, frame.height as usize);
    let (canvas_width, canvas_height) = (source_height, source_width);
    let content_width = (source_width * canvas_height / source_height).max(1);
    let left = (canvas_width - content_width) / 2;
    canvas.resize(frame.rgba.len(), 0);
    for (y, row) in canvas.chunks_exact_mut(canvas_width * 4).enumerate() {
        let source_y = y * source_height / canvas_height;
        let source_row = &frame.rgba[source_y * source_width * 4..][..source_width * 4];
        let (before, rest) = row.split_at_mut(left * 4);
        let (content, after) = rest.split_at_mut(content_width * 4);
        for padding in before.chunks_exact_mut(4).chain(after.chunks_exact_mut(4)) {
            padding.copy_from_slice(&[0, 0, 0, 255]);
        }
        for (x, pixel) in content.chunks_exact_mut(4).enumerate() {
            let source_x = x * source_width / content_width;
            pixel.copy_from_slice(&source_row[source_x * 4..][..4]);
        }
    }
}

struct Metrics {
    start: Instant,
    frames: u32,
    bytes: u64,
}

struct SenderClock {
    timestamp: u32,
    first_received: Instant,
    minimum: i64,
}

impl SenderClock {
    fn estimate(
        &mut self,
        timestamp: u32,
        received: Instant,
        now: Instant,
        rtt: Option<Duration>,
    ) -> u32 {
        // The clocks have different epochs. Use the smallest observed offset as
        // the transit baseline, plus half the measured ping RTT and decode time.
        let sender_ms = timestamp.wrapping_sub(self.timestamp) as i32 as i64;
        let receiver_ms = received.duration_since(self.first_received).as_millis() as i64;
        let offset = receiver_ms - sender_ms;
        self.minimum = self.minimum.min(offset);
        let elapsed = now.duration_since(received) + rtt.unwrap_or_default() / 2;
        let estimate = (offset - self.minimum) as u64 + elapsed.as_millis() as u64;
        if receiver_ms >= 60_000 {
            self.timestamp = timestamp;
            self.first_received = received;
            self.minimum -= offset;
        }
        estimate.min(u32::MAX as u64) as u32
    }
}

fn publish_webcam<'a>(
    shared: &Mutex<Shared>,
    sink: &mut Option<Box<dyn VirtualCameraSink>>,
    width: u32,
    height: u32,
    pixels: impl FnOnce() -> &'a [u8],
) {
    if let Some(sink) = sink {
        let result = sink.prepare_frame().and_then(|ready| {
            if ready {
                sink.send_frame(width, height, pixels()).map(|_| ())
            } else {
                Ok(())
            }
        });
        let mut shared = shared.lock().unwrap();
        shared.snapshot.telemetry.vcam_consumer_connected = sink.is_connected();
        shared.sink_error = result.err().map(|error| error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_compatibility_keeps_the_full_frame_and_opaque_padding() {
        let frame = DecodedFrame {
            width: 4,
            height: 8,
            timestamp_ms: 0,
            rgba: (0..32).flat_map(|pixel| [pixel, 0, 0, 255]).collect(),
        };
        let mut canvas = Vec::new();
        fit_portrait_canvas(&frame, &mut canvas);
        assert_eq!(canvas.len(), 8 * 4 * 4);
        for (y, row) in canvas.chunks_exact(8 * 4).enumerate() {
            assert_eq!(&row[..12], &[0, 0, 0, 255].repeat(3));
            assert_eq!(
                &row[12..20],
                &[8 * y as u8, 0, 0, 255, 8 * y as u8 + 2, 0, 0, 255]
            );
            assert_eq!(&row[20..], &[0, 0, 0, 255].repeat(3));
        }
    }
}
#[test]
fn fallback_waits_for_keyframe_without_reconfiguring() {
    let now = Instant::now();
    let shared = Mutex::new(Shared::default());
    let mut video = Video::default();
    let mut state = shared.lock().unwrap();
    for msg_type in [
        crate::protocol::MessageType::H264Config,
        crate::protocol::MessageType::H264Keyframe,
    ] {
        state.queue.store(
            crate::protocol::Frame {
                msg_type,
                timestamp_ms: 1,
                payload: vec![1],
            },
            now,
        );
    }
    let revision = state.queue.reconfigure_revision;
    drop(state);
    video.handle_decode_error(&shared, revision, DecoderError::KeyframeRequired, now);
    let mut state = shared.lock().unwrap();
    assert_eq!(state.queue.reconfigure_revision, revision);
    assert!(state.queue.config.is_some());
    assert!(state.queue.is_empty());
    assert!(state.queue.needs_keyframe(now + Duration::from_millis(200)));
    assert!(video.replay_config);
    assert!(video.retry_at.is_none());
}
