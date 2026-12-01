mod ffmpeg;

pub use ffmpeg::FfmpegDecoder;
pub(crate) use ffmpeg::ffmpeg_command;

use std::{io, time::Duration};
use thiserror::Error;

#[derive(Debug, PartialEq, Eq)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub timestamp_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecoderBackend {
    D3d11va,
    Cpu,
}

#[derive(Debug, Error)]
pub enum DecoderError {
    #[error("invalid decoder dimensions {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("invalid H.264 payload length {0}")]
    InvalidPayloadLength(usize),
    #[error("FFmpeg input is full")]
    InputFull,
    #[error("FFmpeg restarted on the CPU and needs H.264 config and a keyframe")]
    KeyframeRequired,
    #[error("FFmpeg stopped{0}")]
    Stopped(String),
    #[error("could not start FFmpeg: {0}")]
    Start(#[source] io::Error),
}

pub trait FrameDecoder: Send {
    /// Queues one Annex-B access unit or one codec configuration payload.
    /// The wire format uses low-delay H.264 with no B-frames.
    /// On `InputFull`, the caller still owns the bytes and may retry.
    fn push_nal(&mut self, annex_b: &[u8], timestamp_ms: u32) -> Result<(), DecoderError>;
    /// Takes the latest decoded frame, if one is ready.
    fn try_recv_frame(&mut self) -> Result<Option<DecodedFrame>, DecoderError>;
    fn recv_frame_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<DecodedFrame>, DecoderError>;
    fn reconfigure(&mut self, width: u32, height: u32) -> Result<(), DecoderError>;
    fn backend(&self) -> DecoderBackend;
}
