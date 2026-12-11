//! One InkForge at a time. A second start leaves the file it was given (if
//! any) for the running one, asks it to show its window, then exits.

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows::core::w;

pub struct Guard(#[allow(dead_code)] HANDLE);
unsafe impl Send for Guard {}

pub enum Role {
    Primary(Guard),
    HandedOff,
}

pub fn acquire(file: Option<&std::path::Path>) -> Role {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\InkForge.Rust.Instance")).unwrap_or_default();
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(f) = file {
                let mut list = std::fs::read_to_string(pending()).unwrap_or_default();
                list.push_str(&f.to_string_lossy());
                list.push('\n');
                let _ = crate::store::write_atomic(&pending(), list.as_bytes(), false);
            }
            if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\InkForge.Rust.Show")) {
                let _ = SetEvent(ev);
            }
            return Role::HandedOff;
        }
        Role::Primary(Guard(mutex))
    }
}

/// Calls `on_show` each time another start asks for the window.
pub fn listen(on_show: impl Fn() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let Ok(ev) = CreateEventW(None, false, false, w!("Local\\InkForge.Rust.Show")) else { return };
        loop {
            WaitForSingleObject(ev, INFINITE);
            on_show();
        }
    });
}

fn pending() -> std::path::PathBuf {
    crate::store::dir().join("open.txt")
}

/// Files other starts asked to open.
pub fn take_files() -> Vec<std::path::PathBuf> {
    let list = std::fs::read_to_string(pending()).unwrap_or_default();
    let _ = std::fs::remove_file(pending());
    list.lines().filter(|l| !l.trim().is_empty()).map(std::path::PathBuf::from).collect()
}
