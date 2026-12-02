//! The subset of the Windows SDK's COM ABI used by the H.264 transform.
use crate::decoder::DecoderError;
use std::{
    ffi::{CStr, c_void},
    io, mem,
    ptr::{NonNull, null, null_mut},
    slice,
};
use windows_sys::{
    Win32::Foundation::{FARPROC, FreeLibrary, HANDLE, HMODULE},
    core::{GUID, HRESULT, IUnknown_Vtbl, PCSTR, PCWSTR},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: PCWSTR, file: HANDLE, flags: u32) -> HMODULE;
    fn GetProcAddress(module: HMODULE, name: PCSTR) -> FARPROC;
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const c_void, flags: u32) -> HRESULT;
    fn CoUninitialize();
    fn CoCreateInstance(
        clsid: *const GUID,
        outer: *mut c_void,
        context: u32,
        iid: *const GUID,
        result: *mut *mut c_void,
    ) -> HRESULT;
}

const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
const CLSCTX_INPROC_SERVER: u32 = 1;
const COINIT_MULTITHREADED: u32 = 0;

pub(super) const NOT_ACCEPTING: HRESULT = 0xc00d36b5_u32 as i32;
pub(super) const NO_MORE_TYPES: HRESULT = 0xc00d36b9_u32 as i32;
pub(super) const STREAM_CHANGE: HRESULT = 0xc00d6d61_u32 as i32;
pub(super) const NEED_MORE_INPUT: HRESULT = 0xc00d6d72_u32 as i32;
pub(super) const BEGIN_STREAMING: u32 = 0x10000000;
pub(super) const END_STREAMING: u32 = 0x10000001;
pub(super) const START_OF_STREAM: u32 = 0x10000003;
pub(super) const OUTPUT_ALLOCATES_SAMPLE: u32 = 0x100 | 0x200;
pub(super) const OUTPUT_NO_SAMPLE: u32 = 0x300;

const DECODER_CLSID: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);
const TRANSFORM_IID: GUID = GUID::from_u128(0xbf94c121_5b05_4e6f_8000_ba598961414d);
const BUFFER_2D_IID: GUID = GUID::from_u128(0x33ae5ea6_4316_436f_8ddd_d73d22f829ec);

pub(super) fn error(message: impl Into<String>) -> DecoderError {
    DecoderError::MediaFoundation(message.into())
}

pub(super) fn check(operation: &str, hr: HRESULT) -> Result<(), DecoderError> {
    if hr < 0 {
        return Err(error(format!("{operation} (HRESULT 0x{:08X})", hr as u32)));
    }
    Ok(())
}

// The interfaces are single pointers to repr(C) vtables. Arrays occupy unused
// slots in SDK order. The first three slots in each table are IUnknown.
#[repr(C)]
pub(super) struct Raw<T>(*const T);

pub(super) struct Com<T>(NonNull<Raw<T>>);

impl<T> Com<T> {
    pub(super) fn as_ptr(&self) -> *mut Raw<T> {
        self.0.as_ptr()
    }

    pub(super) fn vtable(&self) -> &T {
        // A successful COM factory/query supplies the vtable for T.
        unsafe { &*self.0.as_ref().0 }
    }

    pub(super) fn out(
        operation: &str,
        call: impl FnOnce(*mut *mut Raw<T>) -> HRESULT,
    ) -> Result<Self, DecoderError> {
        let mut object = null_mut();
        check(operation, call(&mut object))?;
        unsafe { Self::take(object) }.ok_or_else(|| error(format!("{operation} returned NULL")))
    }

    /// Takes ownership of one COM reference, if present.
    pub(super) unsafe fn take(object: *mut Raw<T>) -> Option<Self> {
        NonNull::new(object).map(Self)
    }

    fn unknown(&self) -> &IUnknown_Vtbl {
        unsafe { &*self.0.cast::<Raw<IUnknown_Vtbl>>().as_ref().0 }
    }
}

impl<T> Drop for Com<T> {
    fn drop(&mut self) {
        unsafe { (self.unknown().Release)(self.as_ptr().cast()) };
    }
}

#[repr(C)]
pub(super) struct Attributes {
    unknown: IUnknown_Vtbl,
    _get_item_through_compare: [usize; 4],
    get_u32: unsafe extern "system" fn(*mut Raw<Self>, *const GUID, *mut u32) -> HRESULT,
    get_u64: unsafe extern "system" fn(*mut Raw<Self>, *const GUID, *mut u64) -> HRESULT,
    _get_double: usize,
    get_guid: unsafe extern "system" fn(*mut Raw<Self>, *const GUID, *mut GUID) -> HRESULT,
    _get_string_length_through_blob_size: [usize; 4],
    get_blob:
        unsafe extern "system" fn(*mut Raw<Self>, *const GUID, *mut u8, u32, *mut u32) -> HRESULT,
    _get_allocated_blob_through_delete_all_items: [usize; 5],
    set_u32: unsafe extern "system" fn(*mut Raw<Self>, *const GUID, u32) -> HRESULT,
    set_u64: unsafe extern "system" fn(*mut Raw<Self>, *const GUID, u64) -> HRESULT,
    _set_double: usize,
    set_guid: unsafe extern "system" fn(*mut Raw<Self>, *const GUID, *const GUID) -> HRESULT,
    _set_string_through_copy_all_items: [usize; 8],
}

impl Com<Attributes> {
    pub(super) fn set_guid(&self, key: &GUID, value: &GUID) -> Result<(), DecoderError> {
        check("IMFAttributes::SetGUID", unsafe {
            (self.vtable().set_guid)(self.as_ptr(), key, value)
        })
    }

    pub(super) fn set_u32(&self, key: &GUID, value: u32) -> Result<(), DecoderError> {
        check("IMFAttributes::SetUINT32", unsafe {
            (self.vtable().set_u32)(self.as_ptr(), key, value)
        })
    }

    pub(super) fn set_u64(&self, key: &GUID, value: u64) -> Result<(), DecoderError> {
        check("IMFAttributes::SetUINT64", unsafe {
            (self.vtable().set_u64)(self.as_ptr(), key, value)
        })
    }

    pub(super) fn get_guid(&self, key: &GUID) -> Result<GUID, DecoderError> {
        let mut value = GUID::default();
        check("IMFAttributes::GetGUID", unsafe {
            (self.vtable().get_guid)(self.as_ptr(), key, &mut value)
        })?;
        Ok(value)
    }

    pub(super) fn get_u32(&self, key: &GUID) -> Option<u32> {
        let mut value = 0;
        let hr = unsafe { (self.vtable().get_u32)(self.as_ptr(), key, &mut value) };
        (hr >= 0).then_some(value)
    }

    pub(super) fn get_u64(&self, key: &GUID) -> Result<u64, DecoderError> {
        let mut value = 0;
        check("IMFAttributes::GetUINT64", unsafe {
            (self.vtable().get_u64)(self.as_ptr(), key, &mut value)
        })?;
        Ok(value)
    }

    pub(super) fn get_blob<const N: usize>(&self, key: &GUID) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        let mut len = 0;
        let hr = unsafe {
            (self.vtable().get_blob)(self.as_ptr(), key, bytes.as_mut_ptr(), N as u32, &mut len)
        };
        (hr >= 0 && len as usize == N).then_some(bytes)
    }
}

#[repr(C)]
pub(super) struct Sample {
    _attributes: Attributes,
    _get_flags_through_set_flags: [usize; 2],
    get_time: unsafe extern "system" fn(*mut Raw<Self>, *mut i64) -> HRESULT,
    set_time: unsafe extern "system" fn(*mut Raw<Self>, i64) -> HRESULT,
    _get_duration_through_get_buffer_by_index: [usize; 4],
    contiguous_buffer:
        unsafe extern "system" fn(*mut Raw<Self>, *mut *mut Raw<MediaBuffer>) -> HRESULT,
    add_buffer: unsafe extern "system" fn(*mut Raw<Self>, *mut Raw<MediaBuffer>) -> HRESULT,
}

impl Com<Sample> {
    pub(super) fn buffer(&self) -> Result<Com<MediaBuffer>, DecoderError> {
        Com::out("IMFSample::ConvertToContiguousBuffer", |buffer| unsafe {
            (self.vtable().contiguous_buffer)(self.as_ptr(), buffer)
        })
    }

    pub(super) fn timestamp(&self) -> Result<u32, DecoderError> {
        let mut time = 0;
        check("IMFSample::GetSampleTime", unsafe {
            (self.vtable().get_time)(self.as_ptr(), &mut time)
        })?;
        u32::try_from(time / 10_000).map_err(|_| error("output timestamp is out of range"))
    }

    pub(super) fn set_timestamp(&self, timestamp_ms: u32) -> Result<(), DecoderError> {
        check("IMFSample::SetSampleTime", unsafe {
            (self.vtable().set_time)(self.as_ptr(), i64::from(timestamp_ms) * 10_000)
        })
    }
}

#[repr(C)]
pub(super) struct MediaBuffer {
    unknown: IUnknown_Vtbl,
    lock: unsafe extern "system" fn(*mut Raw<Self>, *mut *mut u8, *mut u32, *mut u32) -> HRESULT,
    unlock: unsafe extern "system" fn(*mut Raw<Self>) -> HRESULT,
    _get_current_length: usize,
    set_current_length: unsafe extern "system" fn(*mut Raw<Self>, u32) -> HRESULT,
}

#[repr(C)]
struct Buffer2d {
    unknown: IUnknown_Vtbl,
    _lock_2d: usize,
    unlock: unsafe extern "system" fn(*mut Raw<Self>) -> HRESULT,
    _get_scanline_through_copy_from: [usize; 5],
    lock: unsafe extern "system" fn(
        *mut Raw<Self>,
        u32,
        *mut *mut u8,
        *mut i32,
        *mut *mut u8,
        *mut u32,
    ) -> HRESULT,
}

struct Unlock<'a, T>(
    &'a Com<T>,
    unsafe extern "system" fn(*mut Raw<T>) -> HRESULT,
);

impl<T> Drop for Unlock<'_, T> {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0.as_ptr()) };
    }
}

impl Com<MediaBuffer> {
    fn write(&self, bytes: &[u8]) -> Result<(), DecoderError> {
        let mut data = null_mut();
        let mut capacity = 0;
        let table = self.vtable();
        check("IMFMediaBuffer::Lock", unsafe {
            (table.lock)(self.as_ptr(), &mut data, &mut capacity, null_mut())
        })?;
        let lock = Unlock(self, table.unlock);
        if data.is_null() || bytes.len() > capacity as usize {
            return Err(error("input buffer is too small"));
        }
        unsafe { data.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        drop(lock);
        check("IMFMediaBuffer::SetCurrentLength", unsafe {
            (table.set_current_length)(self.as_ptr(), bytes.len() as u32)
        })
    }

    pub(super) fn read<T>(
        &self,
        default_stride: i32,
        read: impl FnOnce(&[u8], i32) -> Result<T, DecoderError>,
    ) -> Result<T, DecoderError> {
        if let Ok(buffer) = Com::<Buffer2d>::out("query IMF2DBuffer2", |out| unsafe {
            (self.unknown().QueryInterface)(self.as_ptr().cast(), &BUFFER_2D_IID, out.cast())
        }) {
            let (mut scanline, mut stride, mut start, mut length) = (null_mut(), 0, null_mut(), 0);
            let table = buffer.vtable();
            let hr = unsafe {
                (table.lock)(
                    buffer.as_ptr(),
                    1,
                    &mut scanline,
                    &mut stride,
                    &mut start,
                    &mut length,
                )
            };
            if hr >= 0 {
                let _lock = Unlock(&buffer, table.unlock);
                let offset = scanline
                    .addr()
                    .checked_sub(start.addr())
                    .filter(|&offset| offset < length as usize)
                    .ok_or_else(|| error("NV12 scanline lies outside its buffer"))?;
                return read(&unsafe { buffer_slice(start, length)? }[offset..], stride);
            }
        }
        let (mut data, mut length) = (null_mut(), 0);
        let table = self.vtable();
        check("IMFMediaBuffer::Lock", unsafe {
            (table.lock)(self.as_ptr(), &mut data, null_mut(), &mut length)
        })?;
        let _lock = Unlock(self, table.unlock);
        read(unsafe { buffer_slice(data, length)? }, default_stride)
    }
}

// The caller must keep the COM buffer locked for the lifetime of the slice.
unsafe fn buffer_slice<'a>(data: *const u8, length: u32) -> Result<&'a [u8], DecoderError> {
    if data.is_null() || length as u64 > isize::MAX as u64 {
        return Err(error("invalid Media Foundation buffer"));
    }
    Ok(unsafe { slice::from_raw_parts(data, length as usize) })
}

#[repr(C)]
#[derive(Default)]
pub(super) struct StreamInfo {
    pub(super) flags: u32,
    pub(super) bytes: u32,
    pub(super) alignment: u32,
}

#[repr(C)]
#[derive(Default)]
pub(super) struct Output {
    pub(super) stream_id: u32,
    pub(super) sample: *mut Raw<Sample>,
    pub(super) status: u32,
    pub(super) events: *mut Raw<IUnknown_Vtbl>,
}

#[repr(C)]
pub(super) struct Transform {
    unknown: IUnknown_Vtbl,
    _get_stream_limits_through_input_info: [usize; 4],
    pub(super) output_info:
        unsafe extern "system" fn(*mut Raw<Self>, u32, *mut StreamInfo) -> HRESULT,
    pub(super) attributes:
        unsafe extern "system" fn(*mut Raw<Self>, *mut *mut Raw<Attributes>) -> HRESULT,
    _get_input_stream_attributes_through_input_available_type: [usize; 5],
    pub(super) output_type:
        unsafe extern "system" fn(*mut Raw<Self>, u32, u32, *mut *mut Raw<Attributes>) -> HRESULT,
    pub(super) set_input_type: SetType,
    pub(super) set_output_type: SetType,
    _get_input_current_type_through_process_event: [usize; 6],
    pub(super) message: unsafe extern "system" fn(*mut Raw<Self>, u32, usize) -> HRESULT,
    pub(super) input:
        unsafe extern "system" fn(*mut Raw<Self>, u32, *mut Raw<Sample>, u32) -> HRESULT,
    pub(super) output:
        unsafe extern "system" fn(*mut Raw<Self>, u32, u32, *mut Output, *mut u32) -> HRESULT,
}

type SetType =
    unsafe extern "system" fn(*mut Raw<Transform>, u32, *mut Raw<Attributes>, u32) -> HRESULT;
type Create<T> = unsafe extern "system" fn(*mut *mut Raw<T>) -> HRESULT;

struct Module(HMODULE);

impl Drop for Module {
    fn drop(&mut self) {
        unsafe { FreeLibrary(self.0) };
    }
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

pub(super) struct Runtime {
    shutdown: unsafe extern "system" fn() -> HRESULT,
    create_type: Create<Attributes>,
    create_sample: Create<Sample>,
    create_buffer: unsafe extern "system" fn(u32, u32, *mut *mut Raw<MediaBuffer>) -> HRESULT,
    _module: Module,
    _apartment: Apartment,
}

impl Runtime {
    pub(super) fn start() -> Result<Self, DecoderError> {
        check("CoInitializeEx", unsafe {
            CoInitializeEx(null(), COINIT_MULTITHREADED)
        })?;
        let apartment = Apartment;
        let module = unsafe {
            LoadLibraryExW(
                windows_sys::w!("mfplat.dll"),
                null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return Err(error(format!(
                "could not load mfplat.dll ({})",
                io::Error::last_os_error()
            )));
        }
        let module = Module(module);
        let lookup = |name: &CStr| {
            unsafe { GetProcAddress(module.0, name.as_ptr().cast()) }
                .ok_or_else(|| error(format!("mfplat.dll lacks {}", name.to_string_lossy())))
        };
        // These names and signatures are declared in mfapi.h. Resolve them
        // dynamically so FeatherCam also starts on systems without MF.
        let start: unsafe extern "system" fn(u32, u32) -> HRESULT =
            unsafe { mem::transmute(lookup(c"MFStartup")?) };
        let shutdown = lookup(c"MFShutdown")?;
        let create_type = lookup(c"MFCreateMediaType")?;
        let create_sample = lookup(c"MFCreateSample")?;
        let create_buffer = lookup(c"MFCreateAlignedMemoryBuffer")?;
        check("MFStartup", unsafe { start(0x00020070, 1) })?; // MF_VERSION, MFSTARTUP_LITE
        Ok(Self {
            shutdown: unsafe { mem::transmute(shutdown) },
            create_type: unsafe { mem::transmute(create_type) },
            create_sample: unsafe { mem::transmute(create_sample) },
            create_buffer: unsafe { mem::transmute(create_buffer) },
            _module: module,
            _apartment: apartment,
        })
    }

    pub(super) fn decoder(&self) -> Result<Com<Transform>, DecoderError> {
        Com::out("create Windows H.264 decoder", |out| unsafe {
            CoCreateInstance(
                &DECODER_CLSID,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &TRANSFORM_IID,
                out.cast::<*mut c_void>(),
            )
        })
    }

    pub(super) fn media_type(&self) -> Result<Com<Attributes>, DecoderError> {
        Com::out("MFCreateMediaType", |out| unsafe {
            (self.create_type)(out)
        })
    }

    pub(super) fn sample(
        &self,
        size: u32,
        alignment: u32,
        data: Option<&[u8]>,
    ) -> Result<Com<Sample>, DecoderError> {
        let sample =
            Com::<Sample>::out("MFCreateSample", |out| unsafe { (self.create_sample)(out) })?;
        let buffer = Com::<MediaBuffer>::out("MFCreateAlignedMemoryBuffer", |out| unsafe {
            (self.create_buffer)(size, alignment, out)
        })?;
        if let Some(data) = data {
            buffer.write(data)?;
        }
        check("IMFSample::AddBuffer", unsafe {
            (sample.vtable().add_buffer)(sample.as_ptr(), buffer.as_ptr())
        })?;
        Ok(sample)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { (self.shutdown)() };
    }
}
