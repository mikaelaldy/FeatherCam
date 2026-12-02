use super::pack_unity_capture_header;
use crate::vcam::{
    FrameTransform, Result, SendOutcome, VcamError, VirtualCameraSink, check_buffer, frame_len,
};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    slice,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    System::{
        Memory::{
            FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
            UnmapViewOfFile,
        },
        Registry::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RegCloseKey, RegOpenKeyExW},
        Threading::{
            CreateEventW, EVENT_MODIFY_STATE, MUTEX_MODIFY_STATE, OpenEventW, OpenMutexW,
            ReleaseMutex, SetEvent, THREAD_SYNCHRONIZE, WaitForSingleObject,
        },
    },
};

const MAX_PIXELS_BYTES: usize = 66_355_200;
const MAPPING_BYTES: usize = 66_355_236;
const HEADER_BYTES: usize = 32;
const MUTEX_WAIT_MS: u32 = 200;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);

pub struct UnityCaptureSink {
    names: Names,
    want: OwnedHandle,
    receiver: Option<Receiver>,
    transform: FrameTransform,
}

impl UnityCaptureSink {
    pub fn new(slot: u8) -> Result<Self> {
        Self::with_names(Names::for_slot(slot)?)
    }

    fn with_names(names: Names) -> Result<Self> {
        let want = owned_handle(
            unsafe { CreateEventW(null(), 0, 0, names.want.as_ptr()) },
            "create UnityCapture Want event",
        )?;
        Ok(Self {
            names,
            want,
            receiver: None,
            transform: FrameTransform::default(),
        })
    }

    pub fn set_transform(&mut self, transform: FrameTransform) {
        self.transform = transform;
    }
}

impl VirtualCameraSink for UnityCaptureSink {
    fn prepare_frame(&mut self) -> Result<bool> {
        // Our handles keep named objects alive. Release idle attachments so they can disappear.
        if self
            .receiver
            .as_ref()
            .is_some_and(|receiver| receiver.last_request.elapsed() >= REQUEST_TIMEOUT)
        {
            self.receiver = None;
        }
        if self.receiver.is_none() {
            self.receiver = Receiver::open(&self.names)?;
        }
        Ok(self.receiver.is_some())
    }

    fn send_frame(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<SendOutcome> {
        let pixel_bytes = frame_len(width, height)?;
        check_buffer(rgba.len(), pixel_bytes)?;
        if pixel_bytes > MAX_PIXELS_BYTES {
            return Err(VcamError::FrameTooLarge {
                max_size: MAX_PIXELS_BYTES,
                pixel_bytes,
            });
        }

        self.prepare_frame()?;
        let Some(receiver) = &mut self.receiver else {
            return Ok(SendOutcome::NoConsumer);
        };

        let transform = FrameTransform {
            bottom_up: true,
            ..self.transform
        };
        let (out_width, out_height) = transform.output_dimensions(width, height);
        let lock = MutexLock::acquire(&receiver.mutex)?;
        // All access to a receiver's view is protected by its named mutex.
        let shared = unsafe {
            slice::from_raw_parts_mut(
                receiver.view.0.Value.cast::<u8>(),
                HEADER_BYTES + pixel_bytes,
            )
        };
        let max_size = u32::from_le_bytes(shared[..4].try_into().unwrap());
        if (max_size as usize) < pixel_bytes {
            return Err(VcamError::FrameTooLarge {
                max_size: max_size as usize,
                pixel_bytes,
            });
        }
        let header = pack_unity_capture_header(max_size, out_width as i32, out_height as i32);
        transform.apply(width, height, rgba, &mut shared[HEADER_BYTES..])?;
        shared[4..HEADER_BYTES].copy_from_slice(&header[4..]);
        lock.release()?;

        if unsafe { SetEvent(receiver.sent.as_raw_handle()) } == 0 {
            return Err(windows_error("signal UnityCapture Sent event"));
        }
        let requested = match unsafe { WaitForSingleObject(self.want.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => true,
            WAIT_TIMEOUT => false,
            _ => return Err(windows_error("poll UnityCapture Want event")),
        };
        if requested {
            receiver.last_request = Instant::now();
        }
        Ok(SendOutcome::Published { requested })
    }

    /// Reports a recent attachment. UnityCapture indicates demand through the Want event.
    fn is_connected(&self) -> bool {
        self.receiver
            .as_ref()
            .is_some_and(|receiver| receiver.last_request.elapsed() < REQUEST_TIMEOUT)
    }
}

impl Drop for UnityCaptureSink {
    fn drop(&mut self) {
        if let Some(receiver) = &self.receiver {
            receiver.clear_width();
        }
    }
}

pub fn is_unity_capture_registered() -> bool {
    let path = wide(r"SOFTWARE\Classes\CLSID\{5C2CD55C-92AD-4999-8666-912BD3E70010}");
    let mut key = null_mut();
    unsafe {
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        RegCloseKey(key);
    }
    true
}

struct Names {
    mutex: Vec<u16>,
    want: Vec<u16>,
    sent: Vec<u16>,
    data: Vec<u16>,
}

impl Names {
    fn for_slot(slot: u8) -> Result<Self> {
        let suffix = match slot {
            0 => String::new(),
            1..=74 => char::from(b'0' + slot).to_string(),
            _ => return Err(VcamError::InvalidSlot(slot)),
        };
        Ok(Self::new("UnityCapture", &suffix))
    }

    fn new(prefix: &str, suffix: &str) -> Self {
        let name = |kind| wide(&format!("{prefix}_{kind}{suffix}"));
        Self {
            mutex: name("Mutx"),
            want: name("Want"),
            sent: name("Sent"),
            data: name("Data"),
        }
    }
}

struct Receiver {
    view: View,
    mutex: OwnedHandle,
    sent: OwnedHandle,
    last_request: Instant,
}

impl Receiver {
    fn open(names: &Names) -> Result<Option<Self>> {
        let Some(mutex) = open_handle(
            unsafe {
                OpenMutexW(
                    THREAD_SYNCHRONIZE | MUTEX_MODIFY_STATE,
                    0,
                    names.mutex.as_ptr(),
                )
            },
            "open UnityCapture mutex",
        )?
        else {
            return Ok(None);
        };
        // The receiver initializes the mapping and its events while holding this mutex.
        let lock = MutexLock::acquire(&mutex)?;
        let Some(mapping) = open_handle(
            unsafe { OpenFileMappingW(FILE_MAP_WRITE, 0, names.data.as_ptr()) },
            "open UnityCapture mapping",
        )?
        else {
            return Ok(None);
        };
        let Some(sent) = open_handle(
            unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, names.sent.as_ptr()) },
            "open UnityCapture Sent event",
        )?
        else {
            return Ok(None);
        };
        let view = View::map(&mapping)?;
        lock.release()?;
        Ok(Some(Self {
            view,
            mutex,
            sent,
            last_request: Instant::now(),
        }))
    }

    fn clear_width(&self) {
        match MutexLock::acquire(&self.mutex) {
            Ok(_lock) => {
                // Width is the second 32-bit field. Zero marks capture inactive.
                unsafe {
                    self.view.0.Value.cast::<u8>().add(4).write_bytes(0, 4);
                }
            }
            Err(error) => tracing::warn!(%error, "could not clear UnityCapture width"),
        }
    }
}

struct View(MEMORY_MAPPED_VIEW_ADDRESS);

// A view lives in the process address space. Its bytes are accessed under the named mutex.
unsafe impl Send for View {}

impl View {
    fn map(mapping: &OwnedHandle) -> Result<Self> {
        let view =
            unsafe { MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_WRITE, 0, 0, MAPPING_BYTES) };
        if view.Value.is_null() {
            return Err(windows_error("map UnityCapture data"));
        }
        Ok(Self(view))
    }
}

impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0);
        }
    }
}

struct MutexLock<'a>(Option<&'a OwnedHandle>);

impl<'a> MutexLock<'a> {
    fn acquire(handle: &'a OwnedHandle) -> Result<Self> {
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), MUTEX_WAIT_MS) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(Some(handle))),
            WAIT_TIMEOUT => Err(VcamError::MutexTimeout),
            _ => Err(windows_error("lock UnityCapture mutex")),
        }
    }

    fn release(mut self) -> Result<()> {
        if unsafe { ReleaseMutex(self.0.take().unwrap().as_raw_handle()) } == 0 {
            return Err(windows_error("release UnityCapture mutex"));
        }
        Ok(())
    }
}

impl Drop for MutexLock<'_> {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            unsafe {
                ReleaseMutex(handle.as_raw_handle());
            }
        }
    }
}

fn wide(string: &str) -> Vec<u16> {
    string.encode_utf16().chain([0]).collect()
}

fn open_handle(raw: HANDLE, operation: &'static str) -> Result<Option<OwnedHandle>> {
    match owned_handle(raw, operation) {
        Ok(handle) => Ok(Some(handle)),
        Err(VcamError::Windows { source, .. })
            if source.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn owned_handle(raw: HANDLE, operation: &'static str) -> Result<OwnedHandle> {
    if raw.is_null() {
        return Err(windows_error(operation));
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn windows_error(operation: &'static str) -> VcamError {
    VcamError::Windows {
        operation,
        source: io::Error::last_os_error(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::{
            Memory::{CreateFileMappingW, PAGE_READWRITE},
            Threading::CreateMutexW,
        },
    };

    #[test]
    fn unity_capture_names_match_the_driver_slots() {
        let default = Names::for_slot(0).unwrap();
        assert_eq!(default.mutex, wide("UnityCapture_Mutx"));
        assert_eq!(default.want, wide("UnityCapture_Want"));
        assert_eq!(default.sent, wide("UnityCapture_Sent"));
        assert_eq!(default.data, wide("UnityCapture_Data"));
        assert_eq!(Names::for_slot(1).unwrap().data, wide("UnityCapture_Data1"));
        assert_eq!(
            Names::for_slot(10).unwrap().data,
            wide("UnityCapture_Data:")
        );
        assert_eq!(
            Names::for_slot(74).unwrap().data,
            wide("UnityCapture_Dataz")
        );
        assert!(matches!(
            Names::for_slot(75),
            Err(VcamError::InvalidSlot(75))
        ));
    }

    #[test]
    fn win32_mock_receiver_reads_frames_signals_and_inactive_width() {
        let prefix = format!("FeatherCamLoopback_{}", std::process::id());
        let mut sink = UnityCaptureSink::with_names(Names::new(&prefix, "")).unwrap();
        let names = Names::new(&prefix, "");
        let rgba: Vec<_> = (1..=16).collect();
        assert!(!sink.is_connected());
        assert_eq!(
            sink.send_frame(2, 2, &rgba).unwrap(),
            SendOutcome::NoConsumer
        );

        let mutex = owned_handle(
            unsafe { CreateMutexW(null(), 0, names.mutex.as_ptr()) },
            "create mock mutex",
        )
        .unwrap();
        let want = owned_handle(
            unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, names.want.as_ptr()) },
            "open sender Want event",
        )
        .unwrap();
        let sent = owned_handle(
            unsafe { CreateEventW(null(), 0, 0, names.sent.as_ptr()) },
            "create mock Sent event",
        )
        .unwrap();
        let mapping = owned_handle(
            unsafe {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    null(),
                    PAGE_READWRITE,
                    0,
                    MAPPING_BYTES as u32,
                    names.data.as_ptr(),
                )
            },
            "create mock mapping",
        )
        .unwrap();
        let receiver = View::map(&mapping).unwrap();
        {
            let _lock = MutexLock::acquire(&mutex).unwrap();
            unsafe {
                receiver
                    .0
                    .Value
                    .cast::<u32>()
                    .write(MAX_PIXELS_BYTES as u32);
            }
        }

        assert_ne!(unsafe { SetEvent(want.as_raw_handle()) }, 0);
        assert_eq!(
            sink.send_frame(2, 2, &rgba).unwrap(),
            SendOutcome::Published { requested: true }
        );
        assert!(sink.is_connected());
        assert_eq!(
            unsafe { WaitForSingleObject(sent.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
        assert_eq!(
            unsafe { WaitForSingleObject(sent.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );
        {
            let _lock = MutexLock::acquire(&mutex).unwrap();
            let bytes = unsafe { slice::from_raw_parts(receiver.0.Value.cast::<u8>(), 48) };
            assert_eq!(
                &bytes[..32],
                &pack_unity_capture_header(MAX_PIXELS_BYTES as u32, 2, 2)
            );
            assert_eq!(&bytes[32..40], &rgba[8..]);
            assert_eq!(&bytes[40..], &rgba[..8]);
        }
        assert_eq!(
            sink.send_frame(2, 2, &rgba).unwrap(),
            SendOutcome::Published { requested: false }
        );
        assert_eq!(
            unsafe { WaitForSingleObject(sent.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
        {
            let _lock = MutexLock::acquire(&mutex).unwrap();
            unsafe {
                receiver.0.Value.cast::<u32>().write(15);
            }
        }
        assert!(matches!(
            sink.send_frame(2, 2, &rgba),
            Err(VcamError::FrameTooLarge {
                max_size: 15,
                pixel_bytes: 16
            })
        ));
        assert_eq!(
            unsafe { WaitForSingleObject(sent.as_raw_handle(), 0) },
            WAIT_TIMEOUT
        );

        drop(sink);
        let _lock = MutexLock::acquire(&mutex).unwrap();
        let fields = unsafe { slice::from_raw_parts(receiver.0.Value.cast::<u32>(), 2) };
        assert_eq!(fields, [15, 0]);
    }
}
