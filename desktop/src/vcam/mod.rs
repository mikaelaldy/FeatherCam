pub mod standby;
mod transform;
mod unity_capture;

pub use transform::{FrameTransform, Rotation};
pub use unity_capture::pack_unity_capture_header;
#[cfg(windows)]
pub use unity_capture::{UnityCaptureSink, is_unity_capture_registered};

use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    NoConsumer,
    Published { requested: bool },
}

#[derive(Debug, Error)]
pub enum VcamError {
    #[error("invalid RGBA frame dimensions {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("RGBA buffer is {actual} bytes, expected {expected}")]
    InvalidBufferLength { expected: usize, actual: usize },
    #[error("UnityCapture slot {0} is out of range")]
    InvalidSlot(u8),
    #[error("UnityCapture accepts {max_size} bytes, but the frame needs {pixel_bytes}")]
    FrameTooLarge { max_size: usize, pixel_bytes: usize },
    #[error("timed out waiting for the UnityCapture mutex")]
    MutexTimeout,
    #[error("{operation}: {source}")]
    Windows {
        operation: &'static str,
        source: std::io::Error,
    },
}

pub type Result<T> = std::result::Result<T, VcamError>;

pub trait VirtualCameraSink: Send {
    /// Discover a consumer before preparing pixels that may never be read.
    fn prepare_frame(&mut self) -> Result<bool> {
        Ok(true)
    }

    fn send_frame(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<SendOutcome>;
    fn is_connected(&self) -> bool;
}

fn frame_len(width: u32, height: u32) -> Result<usize> {
    crate::rgba_len(width, height).ok_or(VcamError::InvalidDimensions { width, height })
}

fn check_buffer(actual: usize, expected: usize) -> Result<()> {
    if actual != expected {
        return Err(VcamError::InvalidBufferLength { expected, actual });
    }
    Ok(())
}
