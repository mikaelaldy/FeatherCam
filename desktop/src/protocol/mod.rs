mod control;

pub use control::{CameraCapability, ClientControl, ServerControl};

use std::io::{self, Read, Write};
use thiserror::Error;

pub const HEADER_LEN: usize = 9;
pub const MAX_PAYLOAD_LEN: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MessageType {
    H264Config = 0x01,
    H264Keyframe = 0x02,
    H264Delta = 0x03,
    ControlJson = 0x04,
    Heartbeat = 0x05,
    /// Raw PCM s16le mono at 48 kHz captured by the phone microphone.
    AudioPcm = 0x06,
}

impl TryFrom<u8> for MessageType {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0x01 => Ok(Self::H264Config),
            0x02 => Ok(Self::H264Keyframe),
            0x03 => Ok(Self::H264Delta),
            0x04 => Ok(Self::ControlJson),
            0x05 => Ok(Self::Heartbeat),
            0x06 => Ok(Self::AudioPcm),
            other => Err(ProtocolError::InvalidMessageType(other)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub msg_type: MessageType,
    pub timestamp_ms: u32,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("invalid message type {0:#04x}")]
    InvalidMessageType(u8),
    #[error("frame payload is {length} bytes, above the {MAX_PAYLOAD_LEN}-byte limit")]
    PayloadTooLarge { length: usize },
    #[error("truncated frame {0}")]
    Truncated(&'static str),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Returns `None` only at the end of a stream between frames.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<Frame>, ProtocolError> {
    let mut header = [0; HEADER_LEN];
    loop {
        match reader.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        }
    }
    read_exact(reader, &mut header[1..], "header")?;

    let [kind, l0, l1, l2, l3, t0, t1, t2, t3] = header;
    let length = u32::from_be_bytes([l0, l1, l2, l3]) as usize;
    check_length(length)?;
    let msg_type = MessageType::try_from(kind)?;
    let mut payload = vec![0; length];
    read_exact(reader, &mut payload, "payload")?;

    Ok(Some(Frame {
        msg_type,
        timestamp_ms: u32::from_be_bytes([t0, t1, t2, t3]),
        payload,
    }))
}

pub fn write_frame<W: Write>(writer: &mut W, frame: &Frame) -> Result<(), ProtocolError> {
    check_length(frame.payload.len())?;
    let mut header = [0; HEADER_LEN];
    header[0] = frame.msg_type as u8;
    header[1..5].copy_from_slice(&(frame.payload.len() as u32).to_be_bytes());
    header[5..].copy_from_slice(&frame.timestamp_ms.to_be_bytes());
    writer.write_all(&header)?;
    writer.write_all(&frame.payload)?;
    Ok(())
}

fn check_length(length: usize) -> Result<(), ProtocolError> {
    if length > MAX_PAYLOAD_LEN {
        return Err(ProtocolError::PayloadTooLarge { length });
    }
    Ok(())
}

fn read_exact(
    reader: &mut impl Read,
    bytes: &mut [u8],
    part: &'static str,
) -> Result<(), ProtocolError> {
    match reader.read_exact(bytes) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            Err(ProtocolError::Truncated(part))
        }
        result => Ok(result?),
    }
}
