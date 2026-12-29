//! One plan and notification icon per root window. No calls into a worker
//! thread on the window procedure stack, including while the taskbar restarts.
use serde::Deserialize;
use std::ptr::null;
use std::{
    cell::{Cell, OnceCell},
    collections::BTreeMap,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Minimize,
    Tray,
    Restore,
    /// Put a window away beside the one that owns it. The owner brings it back.
    Tuck,
    Close,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Fallback {
    Minimize,
    Restore,
}

#[derive(Deserialize)]
pub struct Plan {
    bindings: BTreeMap<String, Action>,
    fallback: Fallback,
}

impl Plan {
    pub fn valid(&self, tray: bool) -> bool {
        // Hiding requires a way back. A system close must always be effective.
        // Tucking away only ever happens beside an owner, see command.
        matches!(
            self.bindings.get("systemClose"),
            Some(Action::Close | Action::Tuck)
        ) && (!self.bindings.values().any(|v| matches!(v, Action::Tray))
            || (tray && matches!(self.bindings.get("trayClick"), Some(Action::Restore))))
    }
}

pub struct Shell {
    plan: OnceCell<Plan>,
    taskbar: u32,
    callback: u32,
    icon: u16,
    tip: String,
    serial: Cell<u32>,
    active: Cell<Option<(HWND, u32)>>,
    background: bool,
}

impl Shell {
    pub fn new(callback: u32, icon: u16, tip: &str, background: bool) -> Self {
        Self {
            plan: OnceCell::new(),
            taskbar: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            callback,
            icon,
            tip: tip.into(),
            background,
            serial: Cell::new(0),
            active: Cell::new(None),
        }
    }
    pub fn available(&self) -> bool {
        self.taskbar != 0
    }
    pub fn install(&self, plan: Plan) -> bool {
        plan.valid(self.available()) && self.plan.set(plan).is_ok()
    }
    unsafe fn notify(&self, h: HWND, id: u32, action: u32) -> bool {
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: id,
            ..Default::default()
        };
        if action != NIM_DELETE {
            n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            n.uCallbackMessage = self.callback;
            n.hIcon = LoadIconW(GetModuleHandleW(null()), self.icon as usize as _);
            if n.hIcon.is_null() {
                return false;
            }
            for (slot, unit) in n.szTip.iter_mut().zip(self.tip.encode_utf16().take(127)) {
                *slot = unit;
            }
        }
        Shell_NotifyIconW(action, &n) != 0
    }

    /// # Safety
    /// The handle must belong to the current STA and still be valid.
    pub unsafe fn remove(&self, h: HWND) {
        if let Some((owner, id)) = self.active.get() {
            if owner == h {
                self.active.set(None);
                self.notify(h, id, NIM_DELETE);
            }
        }
    }

    unsafe fn fallback(&self, h: HWND) {
        self.remove(h);
        if matches!(
            self.plan.get().map(|p| &p.fallback),
            Some(Fallback::Restore)
        ) {
            ShowWindow(h, SW_SHOWNOACTIVATE);
        } else {
            ShowWindow(h, SW_SHOWMINNOACTIVE);
        }
    }

    unsafe fn hide(&self, h: HWND) {
        if self.active.get().is_some() {
            return;
        }
        // Never reuse a serial after a delayed click or failed registration.
        if let Some(id) = self
            .serial
            .get()
            .checked_add(1)
            .filter(|_| self.available())
        {
            self.serial.set(id);
            if self.notify(h, id, NIM_ADD) {
                self.active.set(Some((h, id)));
                ShowWindow(h, SW_HIDE);
                return;
            }
        }
        self.fallback(h);
    }

    /// Dispatch only names from the trusted embedding, never a page's action.
    /// # Safety
    /// The target must be a live window owned by this instance on this STA.
    pub unsafe fn command(&self, h: HWND, name: &str) {
        let owner = GetWindow(h, GW_OWNER);
        let action = if let Some(plan) = self.plan.get() {
            plan.bindings.get(name).copied()
        } else {
            // The application may still be loading, or may have failed to start.
            match name {
                "systemClose" | "close" | "minimize" if !owner.is_null() => Some(Action::Tuck),
                "systemClose" | "close" => Some(Action::Close),
                "minimize" => Some(Action::Minimize),
                _ => None,
            }
        };
        // Without an owner nothing could bring the window back, so it closes.
        let action = match action {
            Some(Action::Tuck) if owner.is_null() => Some(Action::Close),
            other => other,
        };
        match action {
            Some(Action::Tuck) => {
                let front = GetForegroundWindow() == h;
                ShowWindow(h, SW_HIDE);
                if front && !self.background {
                    SetForegroundWindow(owner);
                }
            }
            Some(Action::Close) if name == "systemClose" => {
                DestroyWindow(h);
            }
            Some(Action::Close) => {
                PostMessageW(h, WM_CLOSE, 0, 0);
            }
            Some(Action::Minimize) => {
                self.remove(h);
                ShowWindow(
                    h,
                    if self.background {
                        SW_SHOWMINNOACTIVE
                    } else {
                        SW_MINIMIZE
                    },
                );
            }
            Some(Action::Restore) => {
                self.remove(h);
                activate(h, self.background);
            }
            Some(Action::Tray) => self.hide(h),
            None => {}
        }
    }

    /// # Safety
    /// Forward only the owning root window's actual Win32 messages.
    pub unsafe fn handle(&self, h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
        if msg == WM_CLOSE {
            self.command(h, "systemClose");
            return true;
        }
        if msg == self.callback {
            if self
                .active
                .get()
                .is_some_and(|(owner, id)| owner == h && w == id as usize)
                && matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP)
            {
                self.command(h, "trayClick");
            }
            return true;
        }
        if msg >= 0xc000 && msg == self.taskbar {
            if let Some((owner, id)) = self.active.get() {
                // Display changes can leave an existing icon in place.
                if h == owner && !self.notify(h, id, NIM_ADD) && !self.notify(h, id, NIM_MODIFY) {
                    self.fallback(h);
                }
            }
            return true;
        }
        false
    }
}

/// # Safety
/// The handle must be a live window owned by the caller.
unsafe fn activate(h: HWND, background: bool) {
    if IsIconic(h) != 0 || IsWindowVisible(h) == 0 {
        ShowWindow(
            h,
            if background {
                SW_SHOWNOACTIVATE
            } else {
                SW_RESTORE
            },
        );
    }
    if !background {
        SetForegroundWindow(h);
    }
}
