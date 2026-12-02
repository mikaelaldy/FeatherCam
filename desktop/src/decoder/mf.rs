mod ffi;

use super::{
    DecodedFrame, DecoderBackend, DecoderError, FrameDecoder, has_coded_picture, nal_types,
    validate_dimensions, validate_payload,
};
use ffi::{Attributes, Com, Output, Runtime, StreamInfo, Transform, check, error};
use std::{
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};
use windows_sys::core::GUID;

const MAJOR_TYPE: GUID = GUID::from_u128(0x48eba18e_f8c9_4687_bf11_0a74c9f96a8f);
const SUBTYPE: GUID = GUID::from_u128(0xf7e34c9a_42e8_4714_b74b_cb29d72c35e5);
const FRAME_SIZE: GUID = GUID::from_u128(0x1652c33d_d6b2_4012_b834_72030849a37d);
const INTERLACE_MODE: GUID = GUID::from_u128(0xe2724bb8_e676_4806_b4b2_a8d6efb44ccd);
const PIXEL_ASPECT_RATIO: GUID = GUID::from_u128(0xc6376a1e_8d0a_4027_be45_6d9a0ad39bb6);
const DEFAULT_STRIDE: GUID = GUID::from_u128(0x644b4e48_1e02_4516_b0eb_c01ca9d49ac6);
const MINIMUM_DISPLAY_APERTURE: GUID = GUID::from_u128(0xd7388766_18fe_48c6_a177_ee894867c8c4);
const GEOMETRIC_APERTURE: GUID = GUID::from_u128(0x66758743_7e5f_400d_980a_aa8596c85696);
const YUV_MATRIX: GUID = GUID::from_u128(0x3e23d450_2c75_4d25_a00e_b91670d12327);
const VIDEO_NOMINAL_RANGE: GUID = GUID::from_u128(0xc21b8ee5_b956_4071_8daf_325edf5cab11);
const AV_LOW_LATENCY_MODE: GUID = GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);
const VIDEO: GUID = video_format(*b"vids");
const H264: GUID = video_format(*b"H264");
const NV12: GUID = video_format(*b"NV12");

const fn video_format(fourcc: [u8; 4]) -> GUID {
    GUID::from_u128(((u32::from_le_bytes(fourcc) as u128) << 96) | 0x0010_8000_00aa00389b71)
}

pub struct MediaFoundationDecoder {
    commands: Option<Sender<Work>>,
    replies: Receiver<Reply>,
    worker: Option<JoinHandle<()>>,
    latest: Option<DecodedFrame>,
}

enum Work {
    Push(Vec<u8>, u32),
    Reconfigure(u32, u32),
}

type Reply = Result<Option<DecodedFrame>, DecoderError>;

impl MediaFoundationDecoder {
    pub fn new(width: u32, height: u32) -> Result<Self, DecoderError> {
        validate_dimensions(width, height)?;
        let (commands, work) = mpsc::channel();
        let (reply, replies) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("feathercam-mf".into())
            .spawn(move || run_worker(width, height, &work, &reply))
            .map_err(|err| error(format!("could not start decoder worker: {err}")))?;
        let decoder = Self {
            commands: Some(commands),
            replies,
            worker: Some(worker),
            latest: None,
        };
        decoder.receive()?;
        Ok(decoder)
    }

    fn submit(&self, work: Work) -> Reply {
        self.commands
            .as_ref()
            .unwrap()
            .send(work)
            .map_err(|_| error("decoder worker stopped"))?;
        self.receive()
    }

    fn receive(&self) -> Reply {
        self.replies
            .recv()
            .map_err(|_| error("decoder worker stopped"))?
    }
}

impl FrameDecoder for MediaFoundationDecoder {
    fn push_nal(&mut self, annex_b: &[u8], timestamp_ms: u32) -> Result<(), DecoderError> {
        validate_payload(annex_b)?;
        if let Some(frame) = self.submit(Work::Push(annex_b.to_vec(), timestamp_ms))? {
            self.latest = Some(frame);
        }
        Ok(())
    }

    fn try_recv_frame(&mut self) -> Reply {
        Ok(self.latest.take())
    }

    fn recv_frame_timeout(&mut self, _timeout: Duration) -> Reply {
        // The synchronous transform drains ready output before replying to Push.
        self.try_recv_frame()
    }

    fn reconfigure(&mut self, width: u32, height: u32) -> Result<(), DecoderError> {
        validate_dimensions(width, height)?;
        self.submit(Work::Reconfigure(width, height))?;
        self.latest = None;
        Ok(())
    }

    fn backend(&self) -> DecoderBackend {
        DecoderBackend::MediaFoundation
    }
}

impl Drop for MediaFoundationDecoder {
    fn drop(&mut self) {
        self.commands.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run_worker(width: u32, height: u32, work: &Receiver<Work>, reply: &Sender<Reply>) {
    let initialize = || {
        let runtime = Runtime::start()?;
        let decoder = Native::new(&runtime, width, height)?;
        Ok((decoder, runtime))
    };
    let (mut decoder, runtime) = match initialize() {
        Ok(pair) => pair,
        Err(error) => {
            let _ = reply.send(Err(error));
            return;
        }
    };
    // Release the transform before MFShutdown and CoUninitialize.
    if reply.send(Ok(None)).is_ok() {
        while let Ok(work) = work.recv() {
            let result = match work {
                Work::Push(bytes, timestamp) => decoder.push(&runtime, bytes, timestamp),
                Work::Reconfigure(width, height) => {
                    Native::new(&runtime, width, height).map(|new| {
                        decoder = new;
                        None
                    })
                }
            };
            if reply.send(result).is_err() {
                break;
            }
        }
    }
    drop(decoder);
    drop(runtime);
}

struct Native {
    transform: Com<Transform>,
    layout: Layout,
    stream: StreamInfo,
    config: Vec<u8>,
}

impl Native {
    fn new(runtime: &Runtime, width: u32, height: u32) -> Result<Self, DecoderError> {
        let transform = runtime.decoder()?;
        let table = transform.vtable();
        if let Ok(attributes) = Com::out("IMFTransform::GetAttributes", |out| unsafe {
            (table.attributes)(transform.as_ptr(), out)
        }) {
            let _ = attributes.set_u32(&AV_LOW_LATENCY_MODE, 1);
        }
        let input = runtime.media_type()?;
        input.set_guid(&MAJOR_TYPE, &VIDEO)?;
        input.set_guid(&SUBTYPE, &H264)?;
        input.set_u64(&FRAME_SIZE, (u64::from(width) << 32) | u64::from(height))?;
        input.set_u32(&INTERLACE_MODE, 7)?; // MFVideoInterlace_MixedInterlaceOrProgressive
        input.set_u64(&PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        check("IMFTransform::SetInputType", unsafe {
            (table.set_input_type)(transform.as_ptr(), 0, input.as_ptr(), 0)
        })?;
        let (layout, stream) = Self::set_output(&transform)?;
        for message in [ffi::BEGIN_STREAMING, ffi::START_OF_STREAM] {
            check("IMFTransform::ProcessMessage", unsafe {
                (table.message)(transform.as_ptr(), message, 0)
            })?;
        }
        Ok(Self {
            transform,
            layout,
            stream,
            config: Vec::new(),
        })
    }

    fn set_output(transform: &Com<Transform>) -> Result<(Layout, StreamInfo), DecoderError> {
        let table = transform.vtable();
        for index in 0.. {
            let mut output = null_mut();
            let hr = unsafe { (table.output_type)(transform.as_ptr(), 0, index, &mut output) };
            if hr == ffi::NO_MORE_TYPES {
                break;
            }
            check("IMFTransform::GetOutputAvailableType", hr)?;
            let output =
                unsafe { Com::take(output) }.ok_or_else(|| error("missing output type"))?;
            let format = output.get_guid(&SUBTYPE)?;
            if (format.data1, format.data2, format.data3, format.data4)
                != (NV12.data1, NV12.data2, NV12.data3, NV12.data4)
            {
                continue;
            }
            let layout = Layout::from_type(&output)?;
            check("IMFTransform::SetOutputType", unsafe {
                (table.set_output_type)(transform.as_ptr(), 0, output.as_ptr(), 0)
            })?;
            let mut stream = StreamInfo::default();
            check("IMFTransform::GetOutputStreamInfo", unsafe {
                (table.output_info)(transform.as_ptr(), 0, &mut stream)
            })?;
            return Ok((layout, stream));
        }
        Err(error("the H.264 decoder did not offer NV12 output"))
    }

    fn push(&mut self, runtime: &Runtime, bytes: Vec<u8>, timestamp: u32) -> Reply {
        if !has_coded_picture(&bytes) {
            if nal_types(&bytes).any(|kind| matches!(kind, 7 | 8)) {
                // The wire protocol sends SPS and PPS together, without a
                // picture. Submit them with the next picture and its timestamp.
                self.config = bytes;
            }
            return Ok(None);
        }
        let bytes = if self.config.is_empty() {
            bytes
        } else {
            let mut with_config = std::mem::take(&mut self.config);
            with_config.extend_from_slice(&bytes);
            with_config
        };
        let sample = runtime.sample(bytes.len() as u32, 0, Some(&bytes))?;
        sample.set_timestamp(timestamp)?;
        let process = |transform: &Com<Transform>| unsafe {
            (transform.vtable().input)(transform.as_ptr(), 0, sample.as_ptr(), 0)
        };
        let mut previous = None;
        let mut hr = process(&self.transform);
        if hr == ffi::NOT_ACCEPTING {
            previous = self.drain(runtime)?;
            hr = process(&self.transform);
        }
        check("IMFTransform::ProcessInput", hr)?;
        Ok(self.drain(runtime)?.or(previous))
    }

    fn drain(&mut self, runtime: &Runtime) -> Reply {
        let mut latest = None;
        // The synchronous transform must eventually request more input.
        for _ in 0..32 {
            let supplied = if self.stream.flags & ffi::OUTPUT_ALLOCATES_SAMPLE == 0 {
                Some(runtime.sample(self.stream.bytes, self.stream.alignment, None)?)
            } else {
                None
            };
            let mut output = Output {
                sample: supplied.as_ref().map_or(null_mut(), Com::as_ptr),
                ..Output::default()
            };
            let supplied_ptr = output.sample;
            let mut status = 0;
            let hr = unsafe {
                (self.transform.vtable().output)(
                    self.transform.as_ptr(),
                    0,
                    1,
                    &mut output,
                    &mut status,
                )
            };
            let _events = unsafe { Com::take(output.events) };
            let sample = if supplied_ptr == output.sample {
                supplied
            } else {
                unsafe { Com::take(output.sample) }
            };
            match hr {
                ffi::NEED_MORE_INPUT => return Ok(latest),
                ffi::STREAM_CHANGE => {
                    (self.layout, self.stream) = Self::set_output(&self.transform)?;
                    continue;
                }
                _ => check("IMFTransform::ProcessOutput", hr)?,
            }
            if output.status & ffi::OUTPUT_NO_SAMPLE == ffi::OUTPUT_NO_SAMPLE {
                continue;
            }
            if let Some(sample) = sample {
                let timestamp_ms = sample.timestamp()?;
                let rgba = sample
                    .buffer()?
                    .read(self.layout.default_stride, |data, stride| {
                        self.layout.convert(data, stride)
                    })?;
                latest = Some(DecodedFrame {
                    width: self.layout.aperture.width as u32,
                    height: self.layout.aperture.height as u32,
                    rgba,
                    timestamp_ms,
                });
            }
        }
        Err(error("decoder did not finish draining its output"))
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        unsafe {
            (self.transform.vtable().message)(self.transform.as_ptr(), ffi::END_STREAMING, 0)
        };
    }
}

#[derive(Clone, Copy)]
struct Aperture {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl Aperture {
    fn from_blob(bytes: [u8; 16], width: usize, height: usize) -> Option<Self> {
        // MFVideoArea stores each offset as a fractional word, then an
        // integral signed word. H.264's SPS crop is at whole pixels.
        let x = usize::try_from(i16::from_le_bytes([bytes[2], bytes[3]])).ok()?;
        let y = usize::try_from(i16::from_le_bytes([bytes[6], bytes[7]])).ok()?;
        let w = usize::try_from(i32::from_le_bytes(bytes[8..12].try_into().ok()?)).ok()?;
        let h = usize::try_from(i32::from_le_bytes(bytes[12..16].try_into().ok()?)).ok()?;
        (w > 0 && h > 0 && x + w <= width && y + h <= height).then_some(Self {
            x,
            y,
            width: w,
            height: h,
        })
    }
}

struct Layout {
    width: usize,
    height: usize,
    aperture: Aperture,
    default_stride: i32,
    matrix: Matrix,
}

impl Layout {
    fn from_type(output: &Com<Attributes>) -> Result<Self, DecoderError> {
        let size = output.get_u64(&FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        validate_dimensions(width, height)?;
        let (width, height) = (width as usize, height as usize);
        let aperture = [&MINIMUM_DISPLAY_APERTURE, &GEOMETRIC_APERTURE]
            .iter()
            .find_map(|key| Aperture::from_blob(output.get_blob(key)?, width, height))
            .unwrap_or(Aperture {
                x: 0,
                y: 0,
                width,
                height,
            });
        let default_stride = output
            .get_u32(&DEFAULT_STRIDE)
            .map_or(width.next_multiple_of(2) as i32, |stride| stride as i32);
        let bt709 = match output.get_u32(&YUV_MATRIX) {
            Some(1) => true,
            Some(2) => false,
            _ => aperture.width >= 1280 || aperture.height > 576,
        };
        let full_range = output.get_u32(&VIDEO_NOMINAL_RANGE) == Some(1);
        Ok(Self {
            width,
            height,
            aperture,
            default_stride,
            matrix: Matrix::new(bt709, full_range),
        })
    }

    fn convert(&self, data: &[u8], stride: i32) -> Result<Vec<u8>, DecoderError> {
        let stride = usize::try_from(stride)
            .ok()
            .filter(|&stride| stride >= self.width.next_multiple_of(2))
            .ok_or_else(|| error("invalid NV12 stride"))?;
        let uv_start = stride
            .checked_mul(self.height)
            .ok_or_else(|| error("invalid NV12 plane size"))?;
        let crop = self.aperture;
        let end_x = crop.x + crop.width;
        let last_uv_byte = ((crop.y + crop.height - 1) / 2)
            .checked_mul(stride)
            .and_then(|row| uv_start.checked_add(row))
            .and_then(|row| row.checked_add(end_x.next_multiple_of(2)))
            .ok_or_else(|| error("invalid NV12 plane size"))?;
        if last_uv_byte > data.len() {
            return Err(error(format!(
                "truncated NV12 buffer ({} bytes, need {last_uv_byte})",
                data.len()
            )));
        }

        let mut rgba = vec![0; crop.width * crop.height * 4];
        for (y, pixels) in (crop.y..crop.y + crop.height).zip(rgba.chunks_exact_mut(crop.width * 4))
        {
            let mut y_row = &data[y * stride..][crop.x..end_x];
            let mut uv_row =
                &data[uv_start + y / 2 * stride..][(crop.x & !1)..end_x.next_multiple_of(2)];
            let (mut pixels, _) = pixels.as_chunks_mut::<4>();

            // An odd aperture starts on the second pixel of a chroma pair.
            if crop.x % 2 != 0 {
                pixels[0] = self
                    .matrix
                    .rgba(y_row[0], self.matrix.chroma(uv_row[0], uv_row[1]));
                y_row = &y_row[1..];
                uv_row = &uv_row[2..];
                pixels = &mut pixels[1..];
            }

            let (y_pairs, y_tail) = y_row.as_chunks::<2>();
            let mut uv_pairs = uv_row.as_chunks::<2>().0.iter();
            let (pixel_pairs, pixel_tail) = pixels.as_chunks_mut::<2>();
            for ((&[y0, y1], &[u, v]), [first, second]) in
                y_pairs.iter().zip(uv_pairs.by_ref()).zip(pixel_pairs)
            {
                let chroma = self.matrix.chroma(u, v);
                *first = self.matrix.rgba(y0, chroma);
                *second = self.matrix.rgba(y1, chroma);
            }
            if let &[y] = y_tail {
                let &[u, v] = uv_pairs.next().unwrap();
                pixel_tail[0] = self.matrix.rgba(y, self.matrix.chroma(u, v));
            }
        }
        Ok(rgba)
    }
}

struct Matrix {
    black: i32,
    luma: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

impl Matrix {
    fn new(bt709: bool, full_range: bool) -> Self {
        // BT.601/BT.709 coefficients scaled by 2^14, including nominal range.
        let (black, luma, rv, gu, gv, bu) = match (bt709, full_range) {
            (false, false) => (16, 19077, 26149, 6419, 13320, 33050),
            (true, false) => (16, 19077, 29372, 3494, 8731, 34610),
            (false, true) => (0, 16384, 22970, 5638, 11700, 29032),
            (true, true) => (0, 16384, 25802, 3069, 7670, 30402),
        };
        Self {
            black,
            luma,
            rv,
            gu,
            gv,
            bu,
        }
    }

    fn chroma(&self, u: u8, v: u8) -> [i32; 3] {
        let u = i32::from(u) - 128;
        let v = i32::from(v) - 128;
        [self.rv * v, -(self.gu * u + self.gv * v), self.bu * u]
    }

    fn rgba(&self, y: u8, [r, g, b]: [i32; 3]) -> [u8; 4] {
        let y = (i32::from(y) - self.black) * self.luma;
        let channel = |value: i32| ((value + 8192) >> 14).clamp(0, 255) as u8;
        [channel(y + r), channel(y + g), channel(y + b), 255]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_conversion_uses_padded_stride_and_display_aperture() {
        let layout = Layout {
            width: 4,
            height: 4,
            aperture: Aperture {
                x: 1,
                y: 1,
                width: 3,
                height: 2,
            },
            default_stride: 4,
            matrix: Matrix::new(false, false),
        };
        let data = [
            16, 16, 16, 16, 0, 0, 0, 0, 16, 235, 81, 81, 0, 0, 0, 0, 16, 16, 145, 145, 0, 0, 0, 0,
            16, 16, 16, 16, 0, 0, 0, 0, 128, 128, 90, 240, 0, 0, 0, 0, 128, 128, 54, 34, 0, 0, 0,
            0,
        ];
        let rgba = layout.convert(&data, 8).unwrap();
        assert_eq!(
            rgba,
            [
                255, 255, 255, 255, 254, 0, 0, 255, 254, 0, 0, 255, 0, 0, 0, 255, 0, 255, 1, 255,
                0, 255, 1, 255,
            ]
        );
        assert!(layout.convert(&data[..43], 8).is_err());
        assert!(layout.convert(&data, 3).is_err());
    }

    #[test]
    fn nv12_conversion_respects_bt709_and_full_range() {
        let mut layout = Layout {
            width: 2,
            height: 1,
            aperture: Aperture {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            default_stride: 2,
            matrix: Matrix::new(true, false),
        };
        assert_eq!(
            layout.convert(&[63, 0, 102, 240], 2).unwrap(),
            [255, 1, 0, 255]
        );
        layout.matrix = Matrix::new(true, true);
        assert_eq!(
            layout.convert(&[16, 0, 128, 128], 2).unwrap(),
            [16, 16, 16, 255]
        );
        layout.matrix = Matrix::new(false, true);
        assert_eq!(
            layout.convert(&[76, 0, 85, 255], 2).unwrap(),
            [254, 0, 0, 255]
        );
    }
}
