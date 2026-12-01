use super::{Result, frame_len};

const BACKGROUND: [u8; 4] = [0x17, 0x17, 0x17, 255];
const TITLE: [u8; 4] = [0xf0, 0xf0, 0xf0, 255];
const SUBTITLE: [u8; 4] = [0xa1, 0xa1, 0xa1, 255];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandbyState {
    WaitingForPhone,
    Reconnecting,
}

/// Builds a top-down RGBA8 standby frame. Callers can reuse it until the state or size changes.
pub fn standby_frame(width: u32, height: u32, state: StandbyState) -> Result<Vec<u8>> {
    let mut frame = vec![0; frame_len(width, height)?];
    for pixel in frame.chunks_exact_mut(4) {
        pixel.copy_from_slice(&BACKGROUND);
    }
    let width = width as isize;
    let height = height as isize;
    let status = match state {
        StandbyState::WaitingForPhone => "Waiting for phone",
        StandbyState::Reconnecting => "Reconnecting...",
    };
    let scale = (width / 128).min(height / 42).max(1);
    let top = (height - 24 * scale) / 2;
    let mut card = Card {
        frame: &mut frame,
        width,
        height,
    };
    card.line("FeatherCam", top, scale * 2, TITLE);
    card.line(status, top + 17 * scale, scale, SUBTITLE);
    Ok(frame)
}

struct Card<'a> {
    frame: &'a mut [u8],
    width: isize,
    height: isize,
}

impl Card<'_> {
    fn line(&mut self, text: &str, top: isize, scale: isize, color: [u8; 4]) {
        let left = (self.width - (text.len() as isize * 6 - 1) * scale) / 2;
        for (index, letter) in text.bytes().enumerate() {
            let glyph_left = left + index as isize * 6 * scale;
            for (row, bits) in glyph(letter).into_iter().enumerate() {
                let y = top + row as isize * scale;
                for column in 0..5 {
                    if bits & (0b1_0000 >> column) == 0 {
                        continue;
                    }
                    let x = glyph_left + column * scale;
                    for py in y.max(0)..(y + scale).min(self.height) {
                        for px in x.max(0)..(x + scale).min(self.width) {
                            let offset = ((py * self.width + px) * 4) as usize;
                            self.frame[offset..offset + 4].copy_from_slice(&color);
                        }
                    }
                }
            }
        }
    }
}

// Five bitmap columns per row, from the highest bit to the lowest bit.
fn glyph(letter: u8) -> [u8; 7] {
    match letter {
        b'C' => [14, 17, 16, 16, 16, 17, 14],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'W' => [17, 17, 17, 21, 21, 27, 17],
        b'a' => [0, 0, 14, 1, 15, 17, 15],
        b'c' => [0, 0, 14, 17, 16, 17, 14],
        b'e' => [0, 0, 14, 17, 31, 16, 14],
        b'f' => [6, 8, 8, 28, 8, 8, 8],
        b'g' => [0, 0, 15, 17, 15, 1, 14],
        b'h' => [16, 16, 30, 17, 17, 17, 17],
        b'i' => [4, 0, 12, 4, 4, 4, 14],
        b'm' => [0, 0, 26, 21, 21, 21, 21],
        b'n' => [0, 0, 30, 17, 17, 17, 17],
        b'o' => [0, 0, 14, 17, 17, 17, 14],
        b'p' => [0, 0, 30, 17, 30, 16, 16],
        b'r' => [0, 0, 22, 25, 16, 16, 16],
        b't' => [0, 8, 28, 8, 8, 9, 6],
        b'.' => [0, 0, 0, 0, 0, 0, 4],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standby_has_opaque_background_and_distinct_status_text() {
        let waiting = standby_frame(320, 180, StandbyState::WaitingForPhone).unwrap();
        let reconnecting = standby_frame(320, 180, StandbyState::Reconnecting).unwrap();
        assert_eq!(waiting.len(), 320 * 180 * 4);
        assert_eq!(&waiting[..4], &BACKGROUND);
        assert!(waiting.chunks_exact(4).any(|pixel| pixel == TITLE));
        assert!(waiting.chunks_exact(4).any(|pixel| pixel == SUBTITLE));
        assert!(waiting.chunks_exact(4).all(|pixel| pixel[3] == 255));
        assert_ne!(waiting, reconnecting);
        assert_eq!(
            standby_frame(1, 1, StandbyState::Reconnecting)
                .unwrap()
                .len(),
            4
        );
        assert!(standby_frame(0, 180, StandbyState::WaitingForPhone).is_err());
    }
}
