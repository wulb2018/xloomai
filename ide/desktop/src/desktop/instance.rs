//! One window per delivered program and desk. A new version asks the open one
//! to close, and waits until its process has saved everything and ended. A plain
//! start brings the open window up, or waits the same way when it just closed.
use super::{hidden, PostMessageW, HWND, REPLACED, SUMMON, WM_CLOSE};
use crate::place::Place;
use std::{
    path::Path,
    ptr::null,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
    System::Threading::*,
    UI::WindowsAndMessaging::*,
};

const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) enum Claim {
    Mine,
    AlreadyOpen,
    StillOpen,
}

pub(crate) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Two desks may hold projects of the same name. They must never close each other.
pub(crate) fn key(desk: &Path, app: &str) -> Option<String> {
    let desk = desk.canonicalize().ok()?;
    let text = format!("{}\n{app}", desk.to_str()?.to_lowercase());
    let digest = x_runtime::release::digest(text.as_bytes()).ok()?;
    Some(digest[..16].iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn class(place: &Place) -> String {
    place
        .app
        .as_ref()
        .and_then(|app| key(&place.desk, app))
        .map_or("xloom.studio.desktop".into(), |k| format!("xloom.app.{k}"))
}

fn lock(key: &str) -> Vec<u16> {
    wide(&format!("Local\\xloom-app-{key}"))
}

pub(crate) fn is_open(key: &str) -> bool {
    // SAFETY: the name is terminated and the handle is closed here.
    unsafe {
        let held = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, lock(key).as_ptr());
        !held.is_null() && CloseHandle(held) != 0
    }
}

/// The handle stays open until this process ends, after its session is saved.
pub(crate) fn claim(key: &str, replace: bool) -> Claim {
    // SAFETY: all names are terminated. Messages go to a top-level window of
    // the per-program class, which only this executable registers.
    unsafe {
        let held = CreateMutexW(null(), 0, lock(key).as_ptr());
        let take = |ms| {
            matches!(
                WaitForSingleObject(held, ms),
                WAIT_OBJECT_0 | WAIT_ABANDONED
            )
        };
        if held.is_null() || take(0) {
            return Claim::Mine;
        }
        let class = wide(&format!("xloom.app.{key}"));
        let find = || FindWindowW(class.as_ptr(), null());
        let end = Instant::now() + PATIENCE;
        let mut asked: HWND = std::ptr::null_mut();
        while Instant::now() < end {
            // Without a window the open one is still starting, or still saving
            // after the user closed it. A start must then not vanish silently.
            let open = find();
            if !replace && !open.is_null() && open == asked {
                CloseHandle(held);
                return Claim::AlreadyOpen;
            }
            if !open.is_null() && open != asked {
                if replace {
                    PostMessageW(open, WM_CLOSE, REPLACED, 0);
                } else {
                    let mut owner = 0;
                    GetWindowThreadProcessId(open, &mut owner);
                    if !hidden() {
                        AllowSetForegroundWindow(owner);
                    }
                    PostMessageW(open, SUMMON, 0, 0);
                }
                asked = open;
            }
            if take(100) {
                return Claim::Mine;
            }
        }
        CloseHandle(held);
        Claim::StillOpen
    }
}
