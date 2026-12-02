#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use windows::{UnityCaptureSink, is_unity_capture_registered};

/// Packs the UnityCapture header for RGBA8 with a 1 s timeout. Portrait requires an exact receiver size.
pub fn pack_unity_capture_header(max_size: u32, width: i32, height: i32) -> [u8; 32] {
    let mut header = [0; 32];
    header[..4].copy_from_slice(&max_size.to_le_bytes());
    let resize = i32::from(width >= height);
    for (field, bytes) in [width, height, width, 0, resize, 0, 1000]
        .into_iter()
        .zip(header[4..].chunks_exact_mut(4))
    {
        bytes.copy_from_slice(&field.to_le_bytes());
    }
    header
}
