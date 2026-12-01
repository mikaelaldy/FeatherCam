use super::{Result, check_buffer, frame_len};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameTransform {
    pub mirror_h: bool,
    pub flip_v: bool,
    /// Clockwise rotation applied before the horizontal mirror and vertical flip.
    pub rotation: Rotation,
    /// Write the final image starting at its bottom row.
    pub bottom_up: bool,
}

impl FrameTransform {
    pub fn output_dimensions(self, width: u32, height: u32) -> (u32, u32) {
        match self.rotation {
            Rotation::Deg0 | Rotation::Deg180 => (width, height),
            Rotation::Deg90 | Rotation::Deg270 => (height, width),
        }
    }

    /// Transforms a top-down RGBA8 image into a distinct, preallocated RGBA8 buffer.
    pub fn apply(self, width: u32, height: u32, rgba: &[u8], output: &mut [u8]) -> Result<()> {
        let bytes = frame_len(width, height)?;
        check_buffer(rgba.len(), bytes)?;
        check_buffer(output.len(), bytes)?;

        let (out_width, out_height) = self.output_dimensions(width, height);
        let (out_width, out_height) = (out_width as isize, out_height as isize);
        let (width, height) = (width as isize, height as isize);
        // Each output row walks the input with a fixed pixel stride.
        let (mut start, mut step_x, mut step_y) = match self.rotation {
            Rotation::Deg0 => (0, 1, width),
            Rotation::Deg90 => ((height - 1) * width, -width, 1),
            Rotation::Deg180 => (width * height - 1, -1, -width),
            Rotation::Deg270 => (width - 1, width, -1),
        };
        if self.mirror_h {
            start += (out_width - 1) * step_x;
            step_x = -step_x;
        }
        if self.flip_v ^ self.bottom_up {
            start += (out_height - 1) * step_y;
            step_y = -step_y;
        }

        let row_bytes = (out_width * 4) as usize;
        for (y, row) in output.chunks_exact_mut(row_bytes).enumerate() {
            let mut source = (start + y as isize * step_y) * 4;
            if step_x == 1 {
                let source = source as usize;
                row.copy_from_slice(&rgba[source..source + row_bytes]);
                continue;
            }
            for pixel in row.chunks_exact_mut(4) {
                let offset = source as usize;
                pixel.copy_from_slice(&rgba[offset..offset + 4]);
                source += step_x * 4;
            }
        }
        Ok(())
    }
}
