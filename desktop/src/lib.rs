pub mod audio;
pub mod config;
pub mod decoder;
pub mod diagnostics;
#[cfg(windows)]
mod process;
pub mod protocol;
pub mod transport;
pub mod vcam;

fn rgba_len(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    let len = u64::from(width)
        .checked_mul(u64::from(height))?
        .checked_mul(4)?;
    (len <= isize::MAX as u64).then_some(len as usize)
}
