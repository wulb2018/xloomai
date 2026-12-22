//! 应用自己的窗口：上面是界面，最下面一条是“想改什么”，点开就是和 IDE 一样的输入框。

use std::{
    cell::Cell,
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

use super::{
    draw::gdi,
    pages::{self, Which},
    system_is_dark, wide, DARK, LIGHT,
};
use crate::site::Look;

const BAR: i32 = 30;
const TEXT: &str = "想改什么？点这里说";
const TEXT_BUSY: &str = "正在改，点这里看进度";

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    /// 说话的小窗口。
    static TALK: Cell<HWND> = const { Cell::new(null_mut()) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static HOT: Cell<bool> = const { Cell::new(false) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// 新的一份要接着开，请这一份关掉，不用再问用户。
pub const WM_LEAVE: u32 = WM_APP + 9;

/// 窗口类的名字。同一个应用打开第二次时，靠它找到已经开着的那个。
pub fn class(name: &str) -> String {
    format!("xloom.app.{name}")
}

pub unsafe fn create(name: &str, look: &Look) -> HWND {
    let module = GetModuleHandleW(null());
    let class = wide(&class(name));
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: module,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hIcon: LoadIconW(module, 1 as _),
        lpszClassName: class.as_ptr(),
        ..Default::default()
    });
    let mut style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    if !look.resizable {
        style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
    }
    let window = CreateWindowExW(
        0,
        class.as_ptr(),
        wide(&look.title).as_ptr(),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        400,
        400,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    WINDOW.set(window);
    size(look);
    restyle(window);
    window
}

/// 按应用要的大小摆好，放不下就缩到屏幕里。
unsafe fn size(look: &Look) {
    let window = WINDOW.get();
    let dpi = GetDpiForWindow(window);
    let px = |n: i32| n * dpi as i32 / 96;
    let mut r = RECT { left: 0, top: 0, right: px(look.width), bottom: px(look.height + BAR) };
    AdjustWindowRectExForDpi(&mut r, GetWindowLongPtrW(window, GWL_STYLE) as u32, 0, 0, dpi);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut info);
    let area = info.rcWork;
    let (w, h) = (
        (r.right - r.left).min(area.right - area.left),
        (r.bottom - r.top).min(area.bottom - area.top),
    );
    let x = area.left + (area.right - area.left - w) / 2;
    let y = area.top + (area.bottom - area.top - h) / 3;
    let (x, y) = if hidden() { (-30_000, -30_000) } else { (x, y) };
    SetWindowPos(window, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
}

/// 换了新版本，标题和大小可能不同。用户自己拉大的窗口不去动它。
pub unsafe fn change(old: &Look, new: &Look) {
    let window = WINDOW.get();
    if window.is_null() || old == new {
        return;
    }
    SetWindowTextW(window, wide(&new.title).as_ptr());
    let mut style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
    let edges = WS_THICKFRAME | WS_MAXIMIZEBOX;
    style = if new.resizable { style | edges } else { style & !edges };
    SetWindowLongPtrW(window, GWL_STYLE, style as isize);
    if (old.width, old.height) != (new.width, new.height) {
        size(new);
    }
    arrange();
}

pub fn set_talk(window: HWND) {
    TALK.set(window);
}

pub fn set_busy(busy: bool) {
    BUSY.set(busy);
    unsafe { InvalidateRect(WINDOW.get(), null(), 0) };
}

/// 自动测试时不在用户的屏幕上弹出窗口。
pub fn hidden() -> bool {
    std::env::var_os("XIDE_HIDDEN").is_some()
}

/// 收着就打开。不抢用户正在打字的地方。
pub fn show_talk() {
    let talk = TALK.get();
    unsafe {
        if !talk.is_null() && IsWindowVisible(talk) == 0 && !hidden() {
            beside(talk);
            ShowWindow(talk, SW_SHOWNOACTIVATE);
        }
    }
}

/// 打开或者收起说话的小窗口。
pub fn toggle() {
    let talk = TALK.get();
    if talk.is_null() {
        return;
    }
    unsafe {
        if IsWindowVisible(talk) != 0 {
            ShowWindow(talk, SW_HIDE);
            SetForegroundWindow(WINDOW.get());
            pages::focus(Which::App);
        } else {
            beside(talk);
            ShowWindow(talk, SW_SHOW);
            SetForegroundWindow(talk);
        }
    }
}

/// 小窗口贴着应用窗口的下边，下面放不下就盖在应用上。
unsafe fn beside(talk: HWND) {
    let (mut a, mut t) = (RECT::default(), RECT::default());
    GetWindowRect(WINDOW.get(), &mut a);
    GetWindowRect(talk, &mut t);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    GetMonitorInfoW(MonitorFromWindow(WINDOW.get(), MONITOR_DEFAULTTONEAREST), &mut info);
    let area = info.rcWork;
    let (w, h) = (t.right - t.left, t.bottom - t.top);
    let x = (a.left + (a.right - a.left - w) / 2).min(area.right - w).max(area.left);
    let y = (a.bottom - 8).min(area.bottom - h).max(area.top);
    SetWindowPos(talk, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
}

unsafe fn bar(window: HWND) -> RECT {
    let mut r = RECT::default();
    GetClientRect(window, &mut r);
    r.top = (r.bottom - BAR * GetDpiForWindow(window) as i32 / 96).max(0);
    r
}

/// 界面占满下面那一条以外的地方。
pub fn arrange() {
    let window = WINDOW.get();
    if window.is_null() {
        return;
    }
    unsafe {
        let mut area = RECT::default();
        GetClientRect(window, &mut area);
        area.bottom = bar(window).top;
        pages::fit(Which::App, area);
        InvalidateRect(window, null(), 0);
    }
}

unsafe fn restyle(window: HWND) {
    let dark = system_is_dark() as i32;
    let set = |what: i32, value: *const core::ffi::c_void| {
        DwmSetWindowAttribute(window, what as u32, value, 4);
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast());
    let caption = gdi(if dark != 0 { DARK.back } else { LIGHT.back });
    set(DWMWA_CAPTION_COLOR, (&raw const caption).cast());
}

unsafe fn paint(window: HWND) {
    let theme = if system_is_dark() { &DARK } else { &LIGHT };
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(window, &mut ps);
    let mut all = RECT::default();
    GetClientRect(window, &mut all);
    let r = bar(window);
    let fill = |r: &RECT, color: u32| {
        let brush = CreateSolidBrush(gdi(color));
        FillRect(dc, r, brush);
        DeleteObject(brush);
    };
    // 界面还没画出来时，上面先是同一个底色，不闪白。
    fill(&RECT { bottom: r.top, ..all }, theme.back);
    fill(&r, if HOT.get() { theme.hot } else { theme.back });
    fill(&RECT { bottom: r.top + 1, ..r }, theme.line);
    let size = -(13 * GetDpiForWindow(window) as i32 / 96);
    let face = wide("Microsoft YaHei UI");
    let font = CreateFontW(size, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
    let old = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, gdi(if HOT.get() { theme.text } else { theme.faint }));
    let text = wide(if BUSY.get() { TEXT_BUSY } else { TEXT });
    let mut at = r;
    DrawTextW(dc, text.as_ptr(), -1, &mut at, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    SelectObject(dc, old);
    DeleteObject(font);
    EndPaint(window, &ps);
}

unsafe extern "system" fn window_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let point = || POINT { x: (l & 0xffff) as i16 as i32, y: (l >> 16) as i16 as i32 };
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => paint(window),
        WM_SIZE => arrange(),
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(window).max(96) as i32;
            let info = &mut *(l as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: 240 * dpi / 96, y: 200 * dpi / 96 };
        }
        WM_LBUTTONUP if PtInRect(&bar(window), point()) != 0 => toggle(),
        WM_MOUSEMOVE => {
            let hot = PtInRect(&bar(window), point()) != 0;
            if hot != HOT.replace(hot) {
                InvalidateRect(window, null(), 0);
            }
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE => {
            HOT.set(false);
            InvalidateRect(window, null(), 0);
        }
        WM_SETCURSOR if HOT.get() && (l & 0xffff) as u32 == HTCLIENT => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            return 1;
        }
        WM_KEYDOWN if w == VK_F2 as usize => toggle(),
        WM_SETFOCUS => pages::focus(Which::App),
        WM_SETTINGCHANGE => {
            restyle(window);
            InvalidateRect(window, null(), 0);
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            SetWindowPos(window, null_mut(), r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        WM_CLOSE => {
            // 正在改的时候关掉，改到一半的不会丢，但要让用户知道。
            if BUSY.get() && !ASKED.replace(true) {
                let text = wide("正在改这个软件，现在关掉就停在一半，下次可以接着说。要关掉吗？");
                let title = wide("还没有改完");
                let flags = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2;
                let answer = MessageBoxW(window, text.as_ptr(), title.as_ptr(), flags);
                ASKED.set(false);
                if answer != IDYES {
                    return 0;
                }
            }
            DestroyWindow(window);
        }
        WM_LEAVE => {
            DestroyWindow(window);
        }
        WM_DESTROY => {
            WINDOW.set(null_mut());
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(window, msg, w, l),
    }
    0
}
