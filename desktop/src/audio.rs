//! Plays the phone microphone on a Windows output device.
//!
//! The phone sends raw PCM s16le mono at 48 kHz over the same socket as video.
//! Audio is buffered briefly and resampled to whatever format the selected
//! output device accepts. Picking a virtual audio cable (for example CABLE
//! Input from VB-CABLE) lets recording apps use the phone as their microphone.

use cpal::{
    FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

pub const SAMPLE_RATE: u32 = 48_000;
const BUFFER_MS: usize = 600;
const WORKER_TICK: Duration = Duration::from_millis(40);
const STREAM_IDLE: Duration = Duration::from_secs(2);
const RETRY_DELAY: Duration = Duration::from_secs(1);
const METER_HOLD: Duration = Duration::from_millis(180);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub devices: Vec<String>,
    /// Device currently playing phone audio. Empty while no stream is open.
    pub active: Option<String>,
    pub error: Option<String>,
}

enum Command {
    SetDevice(Option<String>),
    Refresh,
}

#[derive(Default)]
struct Ring {
    samples: VecDeque<i16>,
}

#[derive(Default)]
struct Meter {
    level: f32,
    updated: Option<Instant>,
}

struct Worker {
    ring: Arc<Mutex<Ring>>,
    status: Arc<Mutex<Status>>,
    initial_device: Option<String>,
}

/// Cloneable producer handle held by the transport and the studio.
#[derive(Clone)]
pub struct Handle {
    ring: Arc<Mutex<Ring>>,
    meter: Arc<Mutex<Meter>>,
    status: Arc<Mutex<Status>>,
    commands: mpsc::Sender<Command>,
}

impl Handle {
    /// Queue one PCM s16le mono 48 kHz payload from the phone.
    pub fn push(&self, pcm: &[u8]) {
        if pcm.len() < 2 {
            return;
        }
        let usable = pcm.len() & !1;
        {
            let mut ring = self.ring.lock().unwrap();
            ring.samples.reserve(usable / 2);
            for chunk in pcm[..usable].chunks_exact(2) {
                ring.samples
                    .push_back(i16::from_le_bytes([chunk[0], chunk[1]]));
            }
            let capacity = SAMPLE_RATE as usize * BUFFER_MS / 1000;
            if ring.samples.len() > capacity {
                let excess = ring.samples.len() - capacity;
                ring.samples.drain(..excess);
            }
        }
        let sum = pcm[..usable].chunks_exact(2).fold(0.0_f64, |sum, chunk| {
            let sample = f64::from(i16::from_le_bytes([chunk[0], chunk[1]])) / 32768.0;
            sum + sample * sample
        });
        let rms = (sum / (usable / 2) as f64).sqrt() as f32;
        let target = (rms * 3.0).clamp(0.0, 1.0);
        let mut meter = self.meter.lock().unwrap();
        meter.level = (meter.level * 0.55 + target * 0.45).clamp(0.0, 1.0);
        meter.updated = Some(Instant::now());
    }

    pub fn clear(&self) {
        self.ring.lock().unwrap().samples.clear();
        let mut meter = self.meter.lock().unwrap();
        meter.level = 0.0;
        meter.updated = None;
    }

    pub fn level(&self) -> f32 {
        let meter = self.meter.lock().unwrap();
        match meter.updated {
            Some(updated) if updated.elapsed() < METER_HOLD => meter.level,
            _ => 0.0,
        }
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn set_device(&self, name: Option<String>) {
        let _ = self.commands.send(Command::SetDevice(name));
    }

    pub fn refresh_devices(&self) {
        let _ = self.commands.send(Command::Refresh);
    }
}

pub fn start(device: Option<String>) -> Handle {
    let ring = Arc::new(Mutex::new(Ring::default()));
    let meter = Arc::new(Mutex::new(Meter::default()));
    let status = Arc::new(Mutex::new(Status::default()));
    let (commands, inbox) = mpsc::channel();
    let worker = Worker {
        ring: Arc::clone(&ring),
        status: Arc::clone(&status),
        initial_device: device,
    };
    let _ = thread::Builder::new()
        .name("feathercam-audio".into())
        .spawn(move || worker.run(inbox));
    Handle {
        ring,
        meter,
        status,
        commands,
    }
}

impl Worker {
    fn run(mut self, inbox: mpsc::Receiver<Command>) {
        let host = cpal::default_host();
        let mut desired = self.initial_device.take();
        let mut devices = device_names(&host);
        let mut stream: Option<Stream> = None;
        let mut active: Option<String> = None;
        let mut error: Option<String> = None;
        let mut retry_at: Option<Instant> = None;
        let mut idle_since: Option<Instant> = None;
        self.publish(&devices, &active, &error);
        loop {
            let mut changed = false;
            match inbox.recv_timeout(WORKER_TICK) {
                Ok(Command::SetDevice(name)) => {
                    desired = name;
                    stream = None;
                    active = None;
                    error = None;
                    retry_at = None;
                    idle_since = None;
                    changed = true;
                }
                Ok(Command::Refresh) => {
                    devices = device_names(&host);
                    changed = true;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let buffered = self.ring.lock().unwrap().samples.len();
            if stream.is_none()
                && buffered > 0
                && retry_at.is_none_or(|deadline| Instant::now() >= deadline)
            {
                match open_stream(&host, desired.as_deref(), &self.ring) {
                    Ok((opened, name, notice)) => {
                        stream = Some(opened);
                        active = Some(name);
                        error = notice;
                        retry_at = None;
                        idle_since = None;
                    }
                    Err(message) => {
                        error = Some(message);
                        active = None;
                        retry_at = Some(Instant::now() + RETRY_DELAY);
                        self.ring.lock().unwrap().samples.clear();
                    }
                }
                changed = true;
            }
            if stream.is_some() {
                if buffered == 0 {
                    let since = *idle_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= STREAM_IDLE {
                        stream = None;
                        active = None;
                        idle_since = None;
                        changed = true;
                    }
                } else {
                    idle_since = None;
                }
            }
            if changed {
                self.publish(&devices, &active, &error);
            }
        }
    }

    fn publish(&self, devices: &[String], active: &Option<String>, error: &Option<String>) {
        let mut status = self.status.lock().unwrap();
        let next = Status {
            devices: devices.to_vec(),
            active: active.clone(),
            error: error.clone(),
        };
        if *status != next {
            tracing::debug!(?next, "Audio output changed");
            *status = next;
        }
    }
}

fn device_names(host: &cpal::Host) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(devices) = host.output_devices() {
        for device in devices {
            if let Ok(name) = device.name() {
                if !name.trim().is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

fn find_output(host: &cpal::Host, wanted: &str) -> Option<cpal::Device> {
    host.output_devices()
        .ok()?
        .find(|device| device.name().is_ok_and(|name| name == wanted))
}

fn open_stream(
    host: &cpal::Host,
    desired: Option<&str>,
    ring: &Arc<Mutex<Ring>>,
) -> Result<(Stream, String, Option<String>), String> {
    let (device, notice) = match desired {
        Some(wanted) => match find_output(host, wanted) {
            Some(device) => (device, None),
            None => {
                let device = host.default_output_device().ok_or_else(|| {
                    format!("{wanted} is not available and there is no other output device.")
                })?;
                let actual = device
                    .name()
                    .unwrap_or_else(|_| "the default output".into());
                (
                    device,
                    Some(format!(
                        "{wanted} is not available. Playing through {actual}."
                    )),
                )
            }
        },
        None => (
            host.default_output_device()
                .ok_or_else(|| "No audio output device is available.".to_owned())?,
            None,
        ),
    };
    let name = device
        .name()
        .map_err(|error| format!("Could not read the audio output name: {error}"))?;
    let supported = device
        .default_output_config()
        .map_err(|error| format!("Could not open {name}: {error}"))?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let stream = match format {
        SampleFormat::F32 => build_output::<f32>(&device, &config, ring),
        SampleFormat::I16 => build_output::<i16>(&device, &config, ring),
        SampleFormat::U16 => build_output::<u16>(&device, &config, ring),
        other => {
            return Err(format!(
                "{name} uses an unsupported sample format: {other:?}"
            ));
        }
    }
    .map_err(|error| format!("Could not play through {name}: {error}"))?;
    stream
        .play()
        .map_err(|error| format!("Could not start audio playback on {name}: {error}"))?;
    Ok((stream, name, notice))
}

fn build_output<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    ring: &Arc<Mutex<Ring>>,
) -> Result<Stream, cpal::BuildStreamError>
where
    T: SizedSample + FromSample<f32> + Copy,
{
    let channels = (config.channels as usize).max(1);
    let ring = Arc::clone(ring);
    let mut resampler = Resampler::new(config.sample_rate.0);
    let mut scratch: Vec<i16> = Vec::new();
    let mut mono: Vec<f32> = Vec::new();
    device.build_output_stream(
        config,
        move |output: &mut [T], _| {
            let frames = output.len() / channels;
            let missing = resampler.missing(frames);
            if missing > 0 {
                let mut ring = ring.lock().unwrap();
                let take = missing.min(ring.samples.len());
                scratch.clear();
                scratch.extend(ring.samples.drain(..take));
                drop(ring);
                resampler.push(&scratch);
            }
            mono.clear();
            mono.resize(frames, 0.0);
            resampler.fill(&mut mono);
            for (frame, value) in mono.iter().enumerate() {
                let sample = T::from_sample(*value);
                let base = frame * channels;
                for channel in 0..channels {
                    output[base + channel] = sample;
                }
            }
        },
        |error| tracing::warn!(%error, "Audio output stream error"),
        None,
    )
}

/// Streams mono input into an arbitrary output rate with linear interpolation.
struct Resampler {
    pending: VecDeque<f32>,
    phase: f64,
    step: f64,
}

impl Resampler {
    fn new(output_rate: u32) -> Self {
        Self {
            pending: VecDeque::new(),
            phase: 0.0,
            step: f64::from(SAMPLE_RATE) / f64::from(output_rate.max(1)),
        }
    }

    fn missing(&self, output_frames: usize) -> usize {
        let needed = (output_frames as f64 * self.step).ceil() as usize + 2;
        needed.saturating_sub(self.pending.len())
    }

    fn push(&mut self, samples: &[i16]) {
        self.pending
            .extend(samples.iter().map(|&sample| f32::from(sample) / 32768.0));
    }

    fn fill(&mut self, output: &mut [f32]) {
        for slot in output {
            let index = self.phase.floor() as usize;
            let fraction = (self.phase - index as f64) as f32;
            let first = self.pending.get(index).copied().unwrap_or(0.0);
            let second = self.pending.get(index + 1).copied().unwrap_or(first);
            *slot = first + (second - first) * fraction;
            self.phase += self.step;
        }
        let consumed = (self.phase.floor() as usize).min(self.pending.len());
        self.pending.drain(..consumed);
        self.phase -= consumed as f64;
        if self.phase >= 1.0 {
            // The buffer ran dry mid-callback; start cleanly on the next packet.
            self.phase = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    #[test]
    fn buffers_the_latest_half_second_and_reports_a_level() {
        let (commands, inbox) = mpsc::channel();
        drop(inbox);
        let handle = Handle {
            ring: Arc::new(Mutex::new(Ring::default())),
            meter: Arc::new(Mutex::new(Meter::default())),
            status: Arc::new(Mutex::new(Status::default())),
            commands,
        };
        let loud = pcm(&[16_000; 24_000]);
        handle.push(&loud);
        assert!(handle.level() > 0.4);
        assert_eq!(handle.ring.lock().unwrap().samples.len(), 24_000);
        handle.push(&pcm(&[16_000; 10_000]));
        assert_eq!(
            handle.ring.lock().unwrap().samples.len(),
            SAMPLE_RATE as usize * BUFFER_MS / 1000
        );
        handle.push(&[0xff]);
        assert_eq!(
            handle.ring.lock().unwrap().samples.len(),
            SAMPLE_RATE as usize * BUFFER_MS / 1000
        );
        handle.clear();
        assert_eq!(handle.ring.lock().unwrap().samples.len(), 0);
        assert_eq!(handle.level(), 0.0);
    }

    #[test]
    fn resampler_passes_48k_and_scales_other_rates() {
        let mut same = Resampler::new(48_000);
        same.push(&[1000, 2000, 3000, 4000]);
        let mut output = [0.0; 4];
        same.fill(&mut output);
        for (actual, expected) in output.iter().zip([1000.0, 2000.0, 3000.0, 4000.0]) {
            assert!((actual * 32768.0 - expected).abs() < 1.0, "{output:?}");
        }

        let mut up = Resampler::new(96_000);
        up.push(&[0, 16_384, 0, 0]);
        let mut output = [0.0; 4];
        up.fill(&mut output);
        assert!((output[0]).abs() < 0.001);
        assert!((output[1] - 0.25).abs() < 0.001, "{output:?}");
        assert!((output[2] - 0.5).abs() < 0.001, "{output:?}");
        assert!((output[3] - 0.25).abs() < 0.001, "{output:?}");

        let mut down = Resampler::new(24_000);
        down.push(&[1000, 2000, 3000, 4000]);
        let mut output = [0.0; 2];
        down.fill(&mut output);
        assert!((output[0] * 32768.0 - 1000.0).abs() < 1.0, "{output:?}");
        assert!((output[1] * 32768.0 - 3000.0).abs() < 1.0, "{output:?}");
    }
}
