use eframe::egui;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
    System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, ReleaseMutex,
        SetEvent, WaitForMultipleObjects, WaitForSingleObject,
    },
};

pub struct SingleInstance {
    watcher: Option<ShowWatcher>,
    show_event: OwnedHandle,
    _mutex: OwnedHandle,
}

impl SingleInstance {
    pub fn acquire() -> io::Result<Option<Self>> {
        Self::acquire_named(
            r"Local\FeatherCam_SingleInstance",
            r"Local\FeatherCam_ShowWindow",
        )
    }

    fn acquire_named(mutex_name: &str, show_name: &str) -> io::Result<Option<Self>> {
        let mutex_name = wide_name(mutex_name);
        let show_name = wide_name(show_name);

        // The first instance holds the mutex while it creates the event.
        let (mutex, already_exists) = unsafe {
            let handle = CreateMutexW(null(), 1, mutex_name.as_ptr());
            let already_exists = GetLastError() == ERROR_ALREADY_EXISTS;
            (owned_handle(handle)?, already_exists)
        };

        if already_exists {
            match unsafe { WaitForSingleObject(mutex.as_raw_handle(), INFINITE) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => {}
                _ => return Err(io::Error::last_os_error()),
            }
            let event =
                owned_handle(unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, show_name.as_ptr()) });
            release_mutex(&mutex)?;
            signal(&event?)?;
            return Ok(None);
        }

        let show_event = owned_handle(unsafe { CreateEventW(null(), 0, 0, show_name.as_ptr()) });
        release_mutex(&mutex)?;
        Ok(Some(Self {
            watcher: None,
            show_event: show_event?,
            _mutex: mutex,
        }))
    }

    pub fn watch_for_show_requests(
        &mut self,
        ctx: egui::Context,
        hwnd: isize,
    ) -> io::Result<Arc<AtomicBool>> {
        let stop_event = owned_handle(unsafe { CreateEventW(null(), 1, 0, null()) })?;
        let stop = stop_event.try_clone()?;
        let show = self.show_event.try_clone()?;
        let requested = Arc::new(AtomicBool::new(false));
        let pending = Arc::clone(&requested);
        let thread = thread::Builder::new()
            .name("feathercam-show-window".into())
            .spawn(move || {
                let handles = [stop.as_raw_handle(), show.as_raw_handle()];
                while unsafe {
                    WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE)
                } == WAIT_OBJECT_0 + 1
                {
                    pending.store(true, Ordering::Relaxed);
                    crate::wake_studio(hwnd, true);
                    ctx.request_repaint();
                }
            })?;
        self.watcher = Some(ShowWatcher {
            stop_event,
            thread: Some(thread),
        });
        Ok(requested)
    }
}

struct ShowWatcher {
    stop_event: OwnedHandle,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ShowWatcher {
    fn drop(&mut self) {
        if signal(&self.stop_event).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

fn wide_name(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}

fn owned_handle(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() {
        Err(io::Error::last_os_error())
    } else {
        // These Win32 functions report failure with a null HANDLE.
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }
}

fn release_mutex(mutex: &OwnedHandle) -> io::Result<()> {
    if unsafe { ReleaseMutex(mutex.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn signal(event: &OwnedHandle) -> io::Result<()> {
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;

    #[test]
    fn second_launch_signals_primary_and_guard_can_be_reacquired() {
        let suffix = format!(
            "{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let mutex_name = format!(r"Local\FeatherCam_TestMutex_{suffix}");
        let show_name = format!(r"Local\FeatherCam_TestShow_{suffix}");
        let acquire = || SingleInstance::acquire_named(&mutex_name, &show_name).unwrap();

        let primary = acquire().expect("first launch should acquire the guard");
        let wait_for_show =
            || unsafe { WaitForSingleObject(primary.show_event.as_raw_handle(), 0) };
        assert_eq!(wait_for_show(), WAIT_TIMEOUT);
        assert!(acquire().is_none());
        assert_eq!(wait_for_show(), WAIT_OBJECT_0);
        assert_eq!(wait_for_show(), WAIT_TIMEOUT);

        drop(primary);
        assert!(acquire().is_some());
    }
}
