//! Whether apps are set to light or dark in Windows' settings.
//!
//! The thread sleeps until the setting changes.
use crate::{Background, ColorScheme, Waker};
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WAIT_OBJECT_0},
        System::{
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_QUERY_VALUE, REG_NOTIFY_CHANGE_LAST_SET,
                RRF_RT_REG_DWORD, RegCloseKey, RegGetValueW, RegNotifyChangeKeyValue,
                RegOpenKeyExW,
            },
            Threading::{CreateEventW, INFINITE, WaitForSingleObject},
        },
    },
    core::w,
};

/// Reports the setting at once, when there is one, and each time it changes.
pub(super) fn follow(waker: Waker) -> Background<Option<ColorScheme>> {
    Background::start(waker, |reporter| {
        let Some(setting) = Setting::open() else {
            return;
        };
        let mut before = None;
        loop {
            // First, so that no change is missed between the two.
            let listening = setting.listen();
            let scheme = setting.read();
            if before != Some(scheme) {
                before = Some(scheme);
                reporter.update(Some(scheme));
            }
            if !listening || !setting.wait() {
                return;
            }
        }
    })
}

struct Setting {
    key: HKEY,
    changed: HANDLE,
}

impl Setting {
    fn open() -> Option<Self> {
        let mut key = null_mut();
        // SAFETY: the texts end in zero, and `key` is written before it is used.
        unsafe {
            let result = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                0,
                KEY_QUERY_VALUE | KEY_NOTIFY,
                &mut key,
            );
            if result != ERROR_SUCCESS {
                return None;
            }
            // It resets itself after each wait.
            let changed = CreateEventW(null(), 0, 0, null());
            if changed.is_null() {
                RegCloseKey(key);
                return None;
            }
            Some(Self { key, changed })
        }
    }

    /// Ask to hear about the next change.
    fn listen(&self) -> bool {
        // SAFETY: both handles are open, and this thread stays until it hears about it.
        let result = unsafe {
            RegNotifyChangeKeyValue(self.key, 0, REG_NOTIFY_CHANGE_LAST_SET, self.changed, 1)
        };
        result == ERROR_SUCCESS
    }

    fn wait(&self) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.changed, INFINITE) == WAIT_OBJECT_0 }
    }

    /// Without a value, Windows itself is light.
    fn read(&self) -> ColorScheme {
        let mut light = 1_u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: the value is checked to be a number, which fits in `light`.
        let result = unsafe {
            RegGetValueW(
                self.key,
                null(),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut light).cast(),
                &mut size,
            )
        };
        if result == ERROR_SUCCESS && light == 0 {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }
    }
}

impl Drop for Setting {
    fn drop(&mut self) {
        // SAFETY: both are open and not used again.
        unsafe {
            RegCloseKey(self.key);
            CloseHandle(self.changed);
        }
    }
}
