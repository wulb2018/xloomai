//! Notification area adapter for the editor on its owning STA.
use super::*;
use std::cell::Cell;

const CALLBACK: u32 = WM_APP + 2;
thread_local! {
    static TASKBAR: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    static SERIAL: Cell<u32> = const { Cell::new(0) };
    static ACTIVE: Cell<Option<u32>> = const { Cell::new(None) };
}

pub(super) fn available() -> bool {
    TASKBAR.with(|&message| message != 0)
}

unsafe fn notify(h: HWND, id: u32, action: u32) -> bool {
    let mut n = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: id,
        ..Default::default()
    };
    if action != NIM_DELETE {
        n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        n.uCallbackMessage = CALLBACK;
        n.hIcon = LoadIconW(GetModuleHandleW(null()), 1 as _);
        if n.hIcon.is_null() {
            return false;
        }
        n.szTip[0] = b'X' as u16;
    }
    Shell_NotifyIconW(action, &n) != 0
}

pub(super) unsafe fn remove(h: HWND) {
    if let Some(id) = ACTIVE.take() {
        notify(h, id, NIM_DELETE);
    }
}

pub(super) unsafe fn minimize(h: HWND) {
    remove(h);
    ShowWindow(
        h,
        if hidden() {
            SW_SHOWMINNOACTIVE
        } else {
            SW_MINIMIZE
        },
    );
}

pub(super) unsafe fn hide(h: HWND) {
    if ACTIVE.get().is_some() {
        return;
    }
    // A delayed mouse-up from a previous visit must not restore this visit.
    if let Some(id) = SERIAL.get().checked_add(1).filter(|_| available()) {
        SERIAL.set(id);
        if notify(h, id, NIM_ADD) {
            ACTIVE.set(Some(id));
            ShowWindow(h, SW_HIDE);
            return;
        }
    }
    minimize(h);
}

pub(super) unsafe fn handle(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    if msg == CALLBACK {
        if ACTIVE.get().is_some_and(|id| w == id as usize)
            && matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP)
        {
            remove(h);
            activate(h);
        }
        return true;
    }
    if msg >= 0xc000 && TASKBAR.with(|&message| msg == message) {
        if let Some(id) = ACTIVE.get() {
            // A display change can send the same message with the icon still present.
            if !notify(h, id, NIM_ADD) && !notify(h, id, NIM_MODIFY) {
                remove(h);
                ShowWindow(h, SW_SHOWMINNOACTIVE);
            }
        }
        return true;
    }
    false
}
