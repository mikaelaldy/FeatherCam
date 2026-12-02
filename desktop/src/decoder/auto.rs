use super::{
    DecodedFrame, DecoderBackend, DecoderError, FfmpegDecoder, FrameDecoder,
    ffmpeg::{Input, MAX_STARTUP_BYTES},
    validate_dimensions, validate_payload,
};
use std::time::{Duration, Instant};

const FIRST_FRAME_TIMEOUT: Duration = Duration::from_millis(500);
const MAX_STARTUP_INPUTS: usize = 32;

pub fn has_native_decoder() -> bool {
    #[cfg(windows)]
    {
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *AVAILABLE.get_or_init(|| super::mf::MediaFoundationDecoder::new(1280, 720).is_ok())
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub struct AutoDecoder {
    active: Active,
    size: (u32, u32),
}

enum Active {
    Native {
        decoder: Box<dyn FrameDecoder>,
        startup: Option<Startup>,
    },
    Ffmpeg(FfmpegDecoder),
}

#[derive(Default)]
struct Startup {
    inputs: Vec<Input>,
    bytes: usize,
    first_picture_at: Option<Instant>,
}

impl AutoDecoder {
    pub fn new(width: u32, height: u32) -> Result<Self, DecoderError> {
        Self::with_native(width, height, || {
            #[cfg(windows)]
            {
                Ok(Box::new(super::mf::MediaFoundationDecoder::new(
                    width, height,
                )?))
            }
            #[cfg(not(windows))]
            {
                Err(DecoderError::MediaFoundation(
                    "unavailable on this platform".into(),
                ))
            }
        })
    }

    pub(super) fn with_native(
        width: u32,
        height: u32,
        native: impl FnOnce() -> Result<Box<dyn FrameDecoder>, DecoderError>,
    ) -> Result<Self, DecoderError> {
        validate_dimensions(width, height)?;
        let active = match native() {
            Ok(decoder) => Active::Native {
                decoder,
                startup: Some(Startup::default()),
            },
            Err(error) => {
                tracing::debug!(%error, "native H.264 decoder unavailable");
                Active::Ffmpeg(FfmpegDecoder::new(width, height)?)
            }
        };
        Ok(Self {
            active,
            size: (width, height),
        })
    }

    fn fallback(&mut self, reason: &str) -> Result<&mut FfmpegDecoder, DecoderError> {
        let Active::Native { startup, .. } = &mut self.active else {
            unreachable!("only the native decoder falls back here");
        };
        let (width, height) = self.size;
        let replay = startup
            .as_ref()
            .map_or_else(Vec::new, |startup| startup.inputs.clone());
        let fallback = FfmpegDecoder::with_replay(width, height, replay)?;
        tracing::warn!(%reason, "switching from Media Foundation to FFmpeg");
        self.active = Active::Ffmpeg(fallback);
        let Active::Ffmpeg(decoder) = &mut self.active else {
            unreachable!()
        };
        Ok(decoder)
    }
}

impl FrameDecoder for AutoDecoder {
    fn push_nal(&mut self, annex_b: &[u8], timestamp_ms: u32) -> Result<(), DecoderError> {
        validate_payload(annex_b)?;
        match &mut self.active {
            Active::Ffmpeg(decoder) => decoder.push_nal(annex_b, timestamp_ms),
            Active::Native { decoder, startup } => {
                if let Some(startup) = startup {
                    if startup.inputs.len() == MAX_STARTUP_INPUTS
                        || startup.bytes + annex_b.len() > MAX_STARTUP_BYTES
                    {
                        return self
                            .fallback("first frame exceeded the startup buffer")?
                            .push_nal(annex_b, timestamp_ms);
                    }
                    let input = Input::new(annex_b, timestamp_ms);
                    if input.timestamp_ms.is_some() {
                        startup.first_picture_at.get_or_insert_with(Instant::now);
                    }
                    startup.bytes += annex_b.len();
                    startup.inputs.push(input);
                }
                if let Err(error) = decoder.push_nal(annex_b, timestamp_ms) {
                    let needs_keyframe = startup.is_none();
                    self.fallback(&error.to_string())?;
                    if needs_keyframe {
                        return Err(DecoderError::KeyframeRequired);
                    }
                }
                Ok(())
            }
        }
    }

    fn try_recv_frame(&mut self) -> Result<Option<DecodedFrame>, DecoderError> {
        self.recv_frame_timeout(Duration::ZERO)
    }

    fn recv_frame_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<DecodedFrame>, DecoderError> {
        let (reason, needs_keyframe) = match &mut self.active {
            Active::Ffmpeg(decoder) => return decoder.recv_frame_timeout(timeout),
            Active::Native { decoder, startup } => match decoder.try_recv_frame() {
                Ok(Some(frame)) => {
                    *startup = None;
                    return Ok(Some(frame));
                }
                Ok(None) => {
                    if !startup
                        .as_ref()
                        .and_then(|startup| startup.first_picture_at)
                        .is_some_and(|start| start.elapsed() >= FIRST_FRAME_TIMEOUT)
                    {
                        return Ok(None);
                    }
                    ("first frame timed out".into(), false)
                }
                Err(error) => (error.to_string(), startup.is_none()),
            },
        };
        let fallback = self.fallback(&reason)?;
        if needs_keyframe {
            return Err(DecoderError::KeyframeRequired);
        }
        fallback.recv_frame_timeout(timeout)
    }

    fn reconfigure(&mut self, width: u32, height: u32) -> Result<(), DecoderError> {
        validate_dimensions(width, height)?;
        match &mut self.active {
            Active::Ffmpeg(decoder) => {
                decoder.reconfigure(width, height)?;
                self.size = (width, height);
            }
            Active::Native { decoder, startup } => {
                self.size = (width, height);
                *startup = Some(Startup::default());
                if let Err(error) = decoder.reconfigure(width, height) {
                    self.fallback(&error.to_string())?;
                }
            }
        }
        Ok(())
    }

    fn backend(&self) -> DecoderBackend {
        match &self.active {
            Active::Native { .. } => DecoderBackend::MediaFoundation,
            Active::Ffmpeg(decoder) => decoder.backend(),
        }
    }
}
