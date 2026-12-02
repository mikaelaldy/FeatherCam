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
                shared.clear_video();
                shared.snapshot.telemetry.decoder_backend = None;
                shared.queue.wait_for_keyframe(Instant::now());
            }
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
                    publish_webcam(shared, &mut sink, width, height, pixels);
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
    clock: Option<SenderClock>,
    metrics: Option<Metrics>,
    retry_at: Option<Instant>,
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
                let severe = !matches!(
                    error,
                    DecoderError::InputFull | DecoderError::KeyframeRequired
                );
                if severe {
                    self.decoder = None;
                    self.retry_at = Some(now + Duration::from_secs(1));
                }
                let mut shared = shared.lock().unwrap();
                if shared.snapshot.session_id == self.session
                    && shared.queue.reconfigure_revision == revision
                {
                    shared.queue.reset(now);
                    if severe {
                        shared.decoder_error = Some(error.to_string());
                        shared.snapshot.telemetry.decoder_backend = None;
                    }
                }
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
            (
                shared.queue.pop(),
                restarting.then(|| shared.queue.config.clone()).flatten(),
            )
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
        let mut transform = shared.lock().unwrap().transform;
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
            shared.snapshot.telemetry.decoder_backend =
                self.decoder.as_ref().map(FrameDecoder::backend);
            shared.decoder_error = None;
        }
        self.metrics.as_mut().unwrap().frames += 1;
        *output_size = (frame.width, frame.height);
        publish_webcam(shared, sink, frame.width, frame.height, &frame.rgba);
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

fn publish_webcam(
    shared: &Mutex<Shared>,
    sink: &mut Option<Box<dyn VirtualCameraSink>>,
    width: u32,
    height: u32,
    pixels: &[u8],
) {
    if let Some(sink) = sink {
        let result = sink.send_frame(width, height, pixels);
        let mut shared = shared.lock().unwrap();
        shared.snapshot.telemetry.vcam_consumer_connected = sink.is_connected();
        shared.sink_error = result.err().map(|error| error.to_string());
    }
}
