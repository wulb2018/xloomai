//! Bind this desktop instance's resource, private message and X plan to its STA.
//! Only the root receives notification callbacks. The preview must already
//! have resolved its target from the active document before dispatch.
use super::{hidden, json, Plan, Value, HWND, LPARAM, WM_APP, WPARAM};
use x_window_host::Shell;

const CALLBACK: u32 = WM_APP + 2;
const APP_ICON: u16 = 1;
thread_local! {
    static SHELL: Shell = Shell::new(CALLBACK, APP_ICON, "X", hidden());
}

pub(super) fn available() -> bool {
    SHELL.with(Shell::available)
}

pub(super) fn install(plan: Plan, menu: Value) -> Value {
    if SHELL.with(|shell| shell.install(plan)) {
        json!({"event":"windowMenu","items":menu})
    } else {
        json!({"event":"error","text":x_ide_text::t!("无法安装窗口方案，请重新启动。")})
    }
}

pub(super) unsafe fn handle(root: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    SHELL.with(|shell| shell.handle(root, msg, w, l))
}

pub(super) unsafe fn command(target: HWND, name: &str) {
    SHELL.with(|shell| shell.command(target, name));
}

pub(super) unsafe fn remove(root: HWND) {
    SHELL.with(|shell| shell.remove(root));
}
