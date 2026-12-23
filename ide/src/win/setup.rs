//! 设置和“填 key”的窗口。里面是网页控件，页面在 `setup/`，做事的在 [`crate::setup`]。

use std::ptr::{null, null_mut};

use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

use super::{
    draw::gdi,
    pages::{self, Which},
    shell, system_is_dark, wide,
};
use crate::{setup, site::Look};

/// 网页还没画出来时的底色，和 `setup.css` 里的一样。
const BACK: [u32; 2] = [0xf5f8ff, 0x1b1d26];

/// 没有窗口可以打开时返回空：自动测试时不在用户的屏幕上弹出来。
pub unsafe fn create(which: Which, app: HWND) -> Option<HWND> {
    if shell::hidden() {
        return None;
    }
    let owner = if app.is_null() { super::app()?.window.get() } else { app };
    let Look { title, width, height, .. } = match which {
        Which::Key => Look { title: "填 key".into(), width: 480, height: 330, resizable: true },
        _ => setup::page().look,
    };
    let module = GetModuleHandleW(null());
    let class = wide("xide.setup");
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: module,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hIcon: LoadIconW(module, 1 as _),
        lpszClassName: class.as_ptr(),
        ..Default::default()
    });
    let style = WS_OVERLAPPEDWINDOW & !WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let title = wide(&title);
    let window = CreateWindowExW(
        0, class.as_ptr(), title.as_ptr(), style, 0, 0, 400, 400, owner, null_mut(), module, null(),
    );
    SetWindowLongPtrW(window, GWLP_USERDATA, (which == Which::Key) as isize);
    restyle(window);
    // 放在主人所在的那块屏幕中间，放不下就缩小。
    let dpi = GetDpiForWindow(owner).max(96);
    let px = |n: i32| n * dpi as i32 / 96;
    let mut r = RECT { left: 0, top: 0, right: px(width), bottom: px(height) };
    AdjustWindowRectExForDpi(&mut r, style, 0, 0, dpi);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut info);
    let area = info.rcWork;
    let (w, h) = ((r.right - r.left).min(area.right - area.left), (r.bottom - r.top).min(area.bottom - area.top));
    let x = area.left + (area.right - area.left - w) / 2;
    let y = area.top + (area.bottom - area.top - h) / 2;
    SetWindowPos(window, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    front(window);
    Some(window)
}

pub fn front(window: HWND) {
    unsafe {
        ShowWindow(window, if IsIconic(window) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(window);
    }
}

/// 窗口打不开时说一声，不然按了没有反应。
pub fn failed(why: &str) {
    if !shell::hidden() {
        let flags = MB_ICONWARNING | MB_SETFOREGROUND;
        unsafe { MessageBoxW(null_mut(), wide(why).as_ptr(), wide("打不开设置").as_ptr(), flags) };
    }
}

unsafe fn restyle(window: HWND) {
    let dark = system_is_dark() as i32;
    let caption = gdi(BACK[dark as usize]);
    for (what, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast()),
        (DWMWA_CAPTION_COLOR, (&raw const caption).cast()),
    ] {
        DwmSetWindowAttribute(window, what as u32, value, 4);
    }
}

unsafe extern "system" fn window_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let which = || if GetWindowLongPtrW(window, GWLP_USERDATA) != 0 { Which::Key } else { Which::Settings };
    match msg {
        WM_ERASEBKGND => {
            let mut all = RECT::default();
            GetClientRect(window, &mut all);
            let brush = CreateSolidBrush(gdi(BACK[system_is_dark() as usize]));
            FillRect(w as HDC, &all, brush);
            DeleteObject(brush);
            return 1;
        }
        WM_SIZE => {
            let mut all = RECT::default();
            GetClientRect(window, &mut all);
            pages::fit(which(), all);
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(window).max(96) as i32;
            let info = &mut *(l as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: 420 * dpi / 96, y: 300 * dpi / 96 };
        }
        WM_SETFOCUS => pages::focus(which()),
        WM_SETTINGCHANGE => {
            restyle(window);
            InvalidateRect(window, null(), 1);
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            SetWindowPos(window, null_mut(), r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // 主人关掉时，这里只收到下面那一条。
        WM_CLOSE => {
            pages::closed(which());
            DestroyWindow(window);
        }
        WM_DESTROY => {
            pages::closed(which());
            if which() == Which::Settings {
                super::settled();
            }
        }
        _ => return DefWindowProcW(window, msg, w, l),
    }
    0
}
