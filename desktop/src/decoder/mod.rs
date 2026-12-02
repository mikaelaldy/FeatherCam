mod auto;
mod ffmpeg;
#[cfg(windows)]
pub mod mf;

pub use auto::{AutoDecoder, has_native_decoder};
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
    MediaFoundation,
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
    #[error("the decoder needs H.264 config and a keyframe")]
    KeyframeRequired,
    #[error("FFmpeg stopped{0}")]
    Stopped(String),
    #[error("could not start FFmpeg: {0}")]
    Start(#[source] io::Error),
    #[error("Media Foundation: {0}")]
    MediaFoundation(String),
}

pub(super) const MAX_FRAME_BYTES: usize = 3840 * 2160 * 4;

pub(super) fn validate_dimensions(width: u32, height: u32) -> Result<usize, DecoderError> {
    crate::rgba_len(width, height)
        .filter(|&bytes| bytes <= MAX_FRAME_BYTES)
        .ok_or(DecoderError::InvalidDimensions { width, height })
}

pub(super) fn validate_payload(bytes: &[u8]) -> Result<(), DecoderError> {
    if bytes.is_empty() || bytes.len() > crate::protocol::MAX_PAYLOAD_LEN {
        return Err(DecoderError::InvalidPayloadLength(bytes.len()));
    }
    Ok(())
}

pub(super) fn nal_types(bytes: &[u8]) -> impl Iterator<Item = u8> {
    bytes
        .windows(4)
        .filter(|bytes| bytes[..3] == [0, 0, 1])
        .map(|bytes| bytes[3] & 0x1f)
}

pub(super) fn has_coded_picture(bytes: &[u8]) -> bool {
    nal_types(bytes).any(|kind| matches!(kind, 1..=5))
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
