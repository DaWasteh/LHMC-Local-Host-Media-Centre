#[cfg(target_os = "windows")]
mod platform {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject,
        EVENT_MODIFY_STATE, INFINITE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    const MUTEX_NAME: &str = "Local\\LHMC_Server_SingleInstance_v1";
    const SHOW_EVENT_NAME: &str = "Local\\LHMC_Server_ShowWindow_v1";
    const QUIT_EVENT_NAME: &str = "Local\\LHMC_Server_Quit_v1";

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub struct SingleInstanceGuard {
        _mutex: HANDLE,
        show_event: HANDLE,
        quit_event: HANDLE,
    }

    unsafe impl Send for SingleInstanceGuard {}
    unsafe impl Sync for SingleInstanceGuard {}

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.show_event.is_null() {
                    let _ = CloseHandle(self.show_event);
                }
                if !self.quit_event.is_null() {
                    let _ = CloseHandle(self.quit_event);
                }
                if !self._mutex.is_null() {
                    let _ = CloseHandle(self._mutex);
                }
            }
        }
    }

    pub enum AcquireOutcome {
        Primary(SingleInstanceGuard),
        AlreadyRunningSignaled,
    }

    pub fn acquire_or_notify_existing() -> AcquireOutcome {
        let mutex_w = to_wide(MUTEX_NAME);
        let mutex = unsafe { CreateMutexW(null(), 0, mutex_w.as_ptr()) };
        if !mutex.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let _ = signal_named_event(SHOW_EVENT_NAME);
            unsafe {
                let _ = CloseHandle(mutex);
            }
            return AcquireOutcome::AlreadyRunningSignaled;
        }

        let show_w = to_wide(SHOW_EVENT_NAME);
        let quit_w = to_wide(QUIT_EVENT_NAME);
        let show_event = unsafe { CreateEventW(null(), 0, 0, show_w.as_ptr()) };
        let quit_event = unsafe { CreateEventW(null(), 0, 0, quit_w.as_ptr()) };

        AcquireOutcome::Primary(SingleInstanceGuard {
            _mutex: mutex,
            show_event,
            quit_event,
        })
    }

    pub fn signal_quit_existing() -> bool {
        signal_named_event(QUIT_EVENT_NAME)
    }

    fn signal_named_event(name: &str) -> bool {
        let name_w = to_wide(name);
        let h = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name_w.as_ptr()) };
        if h.is_null() {
            return false;
        }
        let ok = unsafe { SetEvent(h) } != 0;
        unsafe {
            let _ = CloseHandle(h);
        }
        ok
    }

    impl SingleInstanceGuard {
        pub fn spawn_listeners<FShow, FQuit>(&self, on_show: FShow, on_quit: FQuit)
        where
            FShow: Fn() + Send + 'static,
            FQuit: Fn() + Send + 'static,
        {
            if !self.show_event.is_null() {
                let ev = self.show_event as isize;
                std::thread::Builder::new()
                    .name("lhmc-show-listener".into())
                    .spawn(move || {
                        let handle = ev as HANDLE;
                        while !handle.is_null() {
                            let res = unsafe { WaitForSingleObject(handle, INFINITE) };
                            if res == WAIT_OBJECT_0 {
                                on_show();
                            } else {
                                break;
                            }
                        }
                    })
                    .ok();
            }

            if !self.quit_event.is_null() {
                let ev = self.quit_event as isize;
                std::thread::Builder::new()
                    .name("lhmc-quit-listener".into())
                    .spawn(move || {
                        let handle = ev as HANDLE;
                        if !handle.is_null() {
                            let res = unsafe { WaitForSingleObject(handle, INFINITE) };
                            if res == WAIT_OBJECT_0 {
                                on_quit();
                            }
                        }
                    })
                    .ok();
            }
        }
    }

    pub fn bring_hwnd_to_front(hwnd_isize: isize) {
        if hwnd_isize == 0 {
            return;
        }
        let hwnd = hwnd_isize as HWND;
        if hwnd.is_null() {
            return;
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    pub struct SingleInstanceGuard;

    #[allow(dead_code)]
    pub enum AcquireOutcome {
        Primary(SingleInstanceGuard),
        AlreadyRunningSignaled,
    }

    pub fn acquire_or_notify_existing() -> AcquireOutcome {
        AcquireOutcome::Primary(SingleInstanceGuard)
    }

    pub fn signal_quit_existing() -> bool {
        false
    }

    impl SingleInstanceGuard {
        pub fn spawn_listeners<FShow, FQuit>(&self, _on_show: FShow, _on_quit: FQuit)
        where
            FShow: Fn() + Send + 'static,
            FQuit: Fn() + Send + 'static,
        {
        }
    }
}

#[cfg(target_os = "windows")]
pub use platform::bring_hwnd_to_front;
pub use platform::{acquire_or_notify_existing, signal_quit_existing, AcquireOutcome};
