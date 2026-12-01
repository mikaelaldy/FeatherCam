use super::{Result, frame_len};

const BACKGROUND: [u8; 4] = [21, 29, 39, 255];
const TITLE: [u8; 4] = [241, 245, 249, 255];
const SUBTITLE: [u8; 4] = [173, 188, 204, 255];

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
        StandbyState::WaitingForPhone => "WAITING FOR PHONE",
        StandbyState::Reconnecting => "RECONNECTING...",
    };
    let scale = (width / 128).min(height / 42).max(1);
    let top = (height - 24 * scale) / 2;
    let mut card = Card {
        frame: &mut frame,
        width,
        height,
    };
    card.line("FEATHERCAM", top, scale * 2, TITLE);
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
        b'A' => [14, 17, 17, 31, 17, 17, 17],
        b'C' => [14, 17, 16, 16, 16, 17, 14],
        b'E' => [31, 16, 16, 30, 16, 16, 31],
        b'F' => [31, 16, 16, 30, 16, 16, 16],
        b'G' => [14, 17, 16, 23, 17, 17, 14],
        b'H' => [17, 17, 17, 31, 17, 17, 17],
        b'I' => [14, 4, 4, 4, 4, 4, 14],
        b'M' => [17, 27, 21, 21, 17, 17, 17],
        b'N' => [17, 25, 21, 19, 17, 17, 17],
        b'O' => [14, 17, 17, 17, 17, 17, 14],
        b'P' => [30, 17, 17, 30, 16, 16, 16],
        b'R' => [30, 17, 17, 30, 20, 18, 17],
        b'T' => [31, 4, 4, 4, 4, 4, 4],
        b'W' => [17, 17, 17, 21, 21, 27, 17],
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
