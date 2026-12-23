//! 小窗口。打开时只有一个输入框和一个语音按钮；有话要告诉用户时，下面才展开一块文字。
//!
//! 输入框、文字和按钮都是系统控件：输入法、复制粘贴和读屏软件不用另外支持。
//! 窗口过程会重入（改控件的文字会马上收到通知），所以状态都放在 `Cell` / `RefCell` 里，只拿共享引用。

mod draw;
pub mod icon;
pub mod pages;
mod setup;
mod shell;

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    time::Instant,
};

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use windows_sys::{
    core::{BOOL, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
            Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
        UI::{
            Controls::*,
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, ShellExecuteW, HDROP},
            WindowsAndMessaging::*,
        },
    },
};

use crate::{
    settings::home,
    site::Look,
    ui::{Action, Command, Event, Mode},
};
use draw::{gdi, Box as Frame, Canvas};
use crate::screen::Wanted;
use pages::Pages;

const WM_EVENTS: u32 = WM_APP + 1;
const TIMER: usize = 1;
const ID_INPUT: usize = 100;
const ID_PANEL: usize = 101;
const ID_MIC: usize = 102;
const ID_SETUP: usize = 103;
/// 展开区里的按钮从这个编号开始。
const ID_BUTTON: usize = 200;

// 尺寸，单位是 96 DPI 下的像素。
const WIDTH: i32 = 460;
const MARGIN: i32 = 12;
const FIELD: i32 = 44;
/// 设置按钮，没有外框，不抢眼。
const SETUP: i32 = 28;
const GAP: i32 = 8;
const PAD: i32 = 12;
const PANEL_MAX: i32 = 260;
const BUTTON: i32 = 32;
/// 输入框最多长到几行，再多就滚动。
const LINES_MAX: i32 = 6;

const HINT: &str = "想做一个什么软件？";
const HINT_CHANGE: &str = "想改什么，或者要我做什么？";
const HINT_LISTENING: &str = "正在听，再按一次结束";
const HINT_WORKING: &str = "可以随时补充要求";

struct Theme {
    back: u32,
    field: u32,
    line: u32,
    text: u32,
    faint: u32,
    hot: u32,
    accent: u32,
}

const LIGHT: Theme = Theme {
    back: 0xf5f5f7,
    field: 0xffffff,
    line: 0xd4d4da,
    text: 0x1c1c20,
    faint: 0x7a7a84,
    hot: 0xebebef,
    accent: 0x2f6fde,
};
const DARK: Theme = Theme {
    back: 0x1e1e22,
    field: 0x2b2b30,
    line: 0x46464e,
    text: 0xf1f1f4,
    faint: 0x9a9aa4,
    hot: 0x38383f,
    accent: 0x6ea0ff,
};
const RED: u32 = 0xd93a40;

type Queue = Arc<Mutex<VecDeque<Event>>>;

/// 后台用它给窗口发事件，哪个线程都能用。
#[derive(Clone)]
pub struct Sender {
    queue: Queue,
    window: Arc<Mutex<usize>>,
}

impl Sender {
    pub fn send(&self, event: Event) {
        self.queue.lock().unwrap().push_back(event);
        let window = *self.window.lock().unwrap();
        if window != 0 {
            unsafe { PostMessageW(window as HWND, WM_EVENTS, 0, 0) };
        }
    }
}

struct App {
    window: Cell<HWND>,
    input: Cell<HWND>,
    panel: Cell<HWND>,
    mic: Cell<HWND>,
    setup: Cell<HWND>,
    buttons: RefCell<Vec<(HWND, Action)>>,
    dpi: Cell<i32>,
    font: Cell<HFONT>,
    small: Cell<HFONT>,
    icons: Cell<HFONT>,
    dark: Cell<bool>,
    back: Cell<HBRUSH>,
    field: Cell<HBRUSH>,
    mode: Cell<Mode>,
    level: Cell<f32>,
    /// 已经显示的话。
    said: RefCell<String>,
    /// 计划，一行一步。
    plan: RefCell<String>,
    /// 在应用里：这个小窗口平时收着，关掉只是收起来。
    inside: bool,
    /// 附上的文件，发出下一句话时一起给智能体。
    files: RefCell<Vec<PathBuf>>,
    /// 正在打斜杠命令时，对得上的那几个。
    hint: RefCell<String>,
    /// 正在做的这一步，从什么时候开始。
    step: RefCell<Option<(String, Instant)>>,
    /// 输入法正在拼字，这时不画提示文字。
    composing: Cell<bool>,
    hot: Cell<HWND>,
    queue: Queue,
    on: Box<dyn Fn(Command)>,
}

thread_local! {
    static APP: Cell<*const App> = const { Cell::new(null()) };
}

fn app() -> Option<&'static App> {
    // 只在窗口线程里用，而且 `run` 结束之前一直有效。
    unsafe { APP.get().as_ref() }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// 每个应用一把锁，开着的那一份拿着。
unsafe fn lock_of(name: &str) -> HANDLE {
    CreateMutexW(null(), 0, wide(&format!("Local\\xloom-app-{name}")).as_ptr())
}

/// 请开着的应用关掉，等它存好数据退出。
pub fn close_app(name: &str) -> bool {
    unsafe {
        let lock = lock_of(name);
        let old = FindWindowW(wide(&shell::class(name)).as_ptr(), null());
        PostMessageW(old, shell::WM_LEAVE, 0, 0);
        let gone = !old.is_null() && WaitForSingleObject(lock, 30_000) != WAIT_TIMEOUT;
        ReleaseMutex(lock);
        CloseHandle(lock);
        gone
    }
}

/// 做好的应用同时只开一个。已经开着时返回假，并让它到前面来；`replace` 为真就请它关掉，自己接着开。
pub fn only_one(name: &str, replace: bool) -> bool {
    unsafe {
        // 句柄不关，进程结束时系统会放掉。
        let lock = lock_of(name);
        if WaitForSingleObject(lock, 0) != WAIT_TIMEOUT {
            return true;
        }
        let old = FindWindowW(wide(&shell::class(name)).as_ptr(), null());
        if !replace {
            if IsIconic(old) != 0 {
                ShowWindow(old, SW_RESTORE);
            }
            SetForegroundWindow(old);
            return false;
        }
        PostMessageW(old, shell::WM_LEAVE, 0, 0);
        WaitForSingleObject(lock, 30_000) != WAIT_TIMEOUT
    }
}

/// 打开窗口，一直运行到用户关掉它。`app` 是应用的名字和窗口的样子，IDE 没有。
/// `start` 拿到发送端和界面，返回处理用户操作的函数。
pub fn run(
    app: Option<(&str, &Look)>,
    start: impl FnOnce(Sender, Pages, UnboundedReceiver<Wanted>) -> Box<dyn Fn(Command)>,
) {
    let sender = Sender { queue: Queue::default(), window: Arc::default() };
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        pages::com();
        draw::start();
        let owner = app.map_or(null_mut(), |(name, look)| shell::create(name, look));
        let (to, calls) = unbounded_channel();
        let folder = home().join("webview").join(app.map_or("ide", |(name, _)| name));
        let inside = app.is_some();
        let on = start(sender.clone(), pages::start(folder, owner, to), calls);
        let module = GetModuleHandleW(null());
        let class = wide("xide.window");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(module, 1 as PCWSTR),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        let app = App {
            window: Cell::default_null(),
            input: Cell::default_null(),
            panel: Cell::default_null(),
            mic: Cell::default_null(),
            setup: Cell::default_null(),
            buttons: RefCell::default(),
            dpi: Cell::new(96),
            font: Cell::default_null(),
            small: Cell::default_null(),
            icons: Cell::default_null(),
            dark: Cell::new(false),
            back: Cell::default_null(),
            field: Cell::default_null(),
            mode: Cell::new(Mode::Idle),
            level: Cell::new(0.0),
            said: RefCell::default(),
            plan: RefCell::default(),
            inside,
            files: RefCell::default(),
            hint: RefCell::default(),
            step: RefCell::default(),
            composing: Cell::new(false),
            hot: Cell::default_null(),
            queue: sender.queue.clone(),
            on,
        };
        APP.set(&app);
        // 从软件里弹出来的，写软件的名字，免得以为是另一个程序。
        let title = if inside { window_text(owner) } else { "X".into() };
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(&title).as_ptr(),
            WS_CAPTION
                | WS_SYSMENU
                | WS_CLIPCHILDREN
                | if inside { WS_POPUP } else { WS_MINIMIZEBOX },
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            FIELD + MARGIN * 2,
            owner,
            null_mut(),
            module,
            null(),
        );
        *sender.window.lock().unwrap() = window as usize;
        app.place_first();
        if inside {
            shell::set_talk(window);
            let hidden = shell::hidden();
            ShowWindow(owner, if hidden { SW_SHOWNOACTIVATE } else { SW_SHOWNORMAL });
            if !hidden {
                SetForegroundWindow(owner);
            }
        } else {
            ShowWindow(window, SW_SHOWNORMAL);
            SetForegroundWindow(window);
            SetFocus(app.input.get());
        }
        // 窗口还没建好时后台可能已经发过事件。
        PostMessageW(window, WM_EVENTS, 0, 0);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        *sender.window.lock().unwrap() = 0;
        pages::stop();
        APP.set(null());
    }
}

trait Null {
    fn default_null() -> Self;
}
impl Null for Cell<*mut core::ffi::c_void> {
    fn default_null() -> Self {
        Cell::new(null_mut())
    }
}

impl App {
    fn theme(&self) -> &'static Theme {
        if self.dark.get() {
            &DARK
        } else {
            &LIGHT
        }
    }

    /// 96 DPI 下的尺寸换成实际的像素。
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi.get() + 48) / 96
    }

    unsafe fn create(&self, window: HWND) {
        self.window.set(window);
        self.dpi.set(GetDpiForWindow(window) as i32);
        let module = GetModuleHandleW(null());
        let child = |class: &str, text: &str, style: u32, id: usize| {
            CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | style,
                0,
                0,
                10,
                10,
                window,
                id as HMENU,
                module,
                null(),
            )
        };
        let edit = (ES_MULTILINE | ES_AUTOVSCROLL) as u32;
        self.input.set(child("EDIT", "", WS_VISIBLE | WS_TABSTOP | edit, ID_INPUT));
        self.mic.set(child("BUTTON", "", WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32, ID_MIC));
        let flat = WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32;
        self.setup.set(child("BUTTON", "设置", flat, ID_SETUP));
        self.panel.set(child("EDIT", "", WS_TABSTOP | edit | ES_READONLY as u32, ID_PANEL));
        SendMessageW(self.input.get(), EM_SETLIMITTEXT, 20_000, 0);
        SendMessageW(self.panel.get(), EM_SETLIMITTEXT, 0, 0);
        DragAcceptFiles(window, 1);
        for control in [self.input.get(), self.mic.get(), self.setup.get(), self.panel.get()] {
            subclass(control);
            DragAcceptFiles(control, 1);
        }
        self.restyle();
        self.show_mode();
    }

    /// 颜色和字体。DPI 或者系统的深浅色变了，重新来一遍。
    unsafe fn restyle(&self) {
        let window = self.window.get();
        self.dark.set(system_is_dark());
        let theme = self.theme();
        let dark = self.dark.get() as BOOL;
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            size_of::<BOOL>() as u32,
        );
        // 标题栏和窗口同一个颜色，看起来是一整块。Windows 10 不支持，会忽略。
        let caption = gdi(theme.back);
        DwmSetWindowAttribute(
            window,
            DWMWA_CAPTION_COLOR as u32,
            (&raw const caption).cast(),
            size_of::<u32>() as u32,
        );
        for (cell, color) in [(&self.back, theme.back), (&self.field, theme.field)] {
            let old = cell.replace(CreateSolidBrush(gdi(color)));
            DeleteObject(old);
        }
        let icons = if has_font("Segoe Fluent Icons") {
            "Segoe Fluent Icons"
        } else {
            "Segoe MDL2 Assets"
        };
        for (cell, size, face) in [
            (&self.font, 15, "Microsoft YaHei UI"),
            (&self.small, 14, "Microsoft YaHei UI"),
            (&self.icons, 16, icons),
        ] {
            let font = CreateFontW(
                -self.px(size),
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                0,
                wide(face).as_ptr(),
            );
            DeleteObject(cell.replace(font));
        }
        SendMessageW(self.input.get(), WM_SETFONT, self.font.get() as usize, 1);
        SendMessageW(self.panel.get(), WM_SETFONT, self.small.get() as usize, 1);
        // 深色时滚动条也要换成深色的。
        let scroll = wide(if self.dark.get() { "DarkMode_Explorer" } else { "Explorer" });
        for control in [self.input.get(), self.panel.get()] {
            SetWindowTheme(control, scroll.as_ptr(), null());
        }
    }

    /// 第一次显示：屏幕中间偏上，下面留出展开的地方。
    unsafe fn place_first(&self) {
        self.layout();
        let area = self.work_area();
        let mut r = RECT::default();
        GetWindowRect(self.window.get(), &mut r);
        let x = area.left + (area.right - area.left - (r.right - r.left)) / 2;
        let y = area.top + (area.bottom - area.top) * 3 / 10;
        SetWindowPos(self.window.get(), null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
    }

    unsafe fn work_area(&self) -> RECT {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(self.window.get(), MONITOR_DEFAULTTONEAREST), &mut info);
        info.rcWork
    }

    unsafe fn line_height(&self, font: HFONT) -> i32 {
        let dc = GetDC(self.window.get());
        let old = SelectObject(dc, font);
        let mut m = TEXTMETRICW::default();
        GetTextMetricsW(dc, &mut m);
        SelectObject(dc, old);
        ReleaseDC(self.window.get(), dc);
        m.tmHeight
    }

    fn panel_text(&self) -> String {
        // 正在打命令时只看命令，原来的话还在，打完又会出来。
        let hint = self.hint.borrow();
        if !hint.is_empty() {
            return hint.replace('\n', "\r\n");
        }
        let mut out = String::new();
        let files = self.files.borrow();
        if !files.is_empty() {
            let name = |p: &PathBuf| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
            let names: Vec<_> = files.iter().map(name).collect();
            out = format!("附上了：{}（按 Esc 去掉）", names.join("、"));
        }
        let said = self.said.borrow();
        if !out.is_empty() && !said.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&said);
        let plan = self.plan.borrow();
        if !plan.is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&plan);
        }
        if let Some((step, since)) = &*self.step.borrow() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(step);
            let seconds = since.elapsed().as_secs();
            if seconds >= 3 {
                out.push_str(&format!("（{seconds} 秒）"));
            }
        }
        out.replace('\n', "\r\n")
    }

    /// 输入框的外框，窗口里的坐标。
    unsafe fn field_box(&self) -> RECT {
        let mut r = RECT::default();
        GetWindowRect(self.input.get(), &mut r);
        MapWindowPoints(null_mut(), self.window.get(), (&raw mut r).cast(), 2);
        RECT {
            left: self.px(MARGIN),
            top: self.px(MARGIN),
            right: self.px(WIDTH - MARGIN - SETUP - FIELD - GAP),
            bottom: r.bottom + (r.top - self.px(MARGIN)),
        }
    }

    /// 排版。输入框跟着字数长高，展开区跟着文字长高，窗口再跟着它们变。
    unsafe fn layout(&self) {
        let (margin, field, gap, pad) =
            (self.px(MARGIN), self.px(FIELD), self.px(GAP), self.px(PAD));
        let width = self.px(WIDTH);
        let setup = self.px(SETUP);
        let inner = width - margin * 2 - setup - field - gap - pad * 2;
        let place = |control, x, y, w, h| {
            SetWindowPos(control, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        };

        // 行数和宽度有关，先定宽度再数行。
        let line = self.line_height(self.font.get());
        let mut now = RECT::default();
        GetClientRect(self.input.get(), &mut now);
        if now.right != inner {
            place(self.input.get(), margin + pad, margin, inner, line);
        }
        let lines = SendMessageW(self.input.get(), EM_GETLINECOUNT, 0, 0) as i32;
        let shown = lines.clamp(1, LINES_MAX);
        ShowScrollBar(self.input.get(), SB_VERT, (lines > LINES_MAX) as BOOL);
        let text_height = line * shown;
        let above = ((field - line) / 2).max(self.px(6));
        place(self.input.get(), margin + pad, margin + above, inner, text_height);
        let field_height = text_height + above * 2;
        place(self.mic.get(), width - margin - setup - field, margin, field, field);
        // 靠右一点，和窗口的边对齐的是图标，不是它看不见的外框。
        place(self.setup.get(), width - margin - setup + self.px(6), margin + (field - setup) / 2, setup, setup);
        let mut y = margin + field_height + margin;

        let has_text = GetWindowTextLengthW(self.panel.get()) > 0;
        if has_text {
            let line = self.line_height(self.small.get());
            let w = width - margin * 2 - self.px(4);
            GetClientRect(self.panel.get(), &mut now);
            if now.right != w {
                ShowScrollBar(self.panel.get(), SB_VERT, 0);
                place(self.panel.get(), margin + self.px(4), y, w, line);
            }
            let lines = SendMessageW(self.panel.get(), EM_GETLINECOUNT, 0, 0) as i32;
            let max = self.px(PANEL_MAX) / line;
            ShowScrollBar(self.panel.get(), SB_VERT, (lines > max) as BOOL);
            let h = lines.min(max) * line;
            place(self.panel.get(), margin + self.px(4), y, w, h);
            y += h + margin;
        }
        ShowWindow(self.panel.get(), if has_text { SW_SHOWNA } else { SW_HIDE });

        let mut x = margin;
        let buttons = self.buttons.borrow();
        for (button, _) in buttons.iter() {
            let w = self.button_width(*button);
            if x > margin && x + w > width - margin {
                x = margin;
                y += self.px(BUTTON) + gap;
            }
            place(*button, x, y, w, self.px(BUTTON));
            InvalidateRect(*button, null(), 0);
            x += w + gap;
        }
        if !buttons.is_empty() {
            y += self.px(BUTTON) + margin;
        }
        drop(buttons);

        let window = self.window.get();
        let mut r = RECT { left: 0, top: 0, right: width, bottom: y };
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        AdjustWindowRectExForDpi(&mut r, style, 0, 0, self.dpi.get() as u32);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let mut old = RECT::default();
        GetWindowRect(window, &mut old);
        if (old.right - old.left, old.bottom - old.top) != (w, h) {
            // 变高以后不能伸到屏幕外面。
            let top = old.top.min(self.work_area().bottom - h).max(self.work_area().top);
            SetWindowPos(window, null_mut(), old.left, top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        InvalidateRect(window, null(), 0);
        InvalidateRect(self.input.get(), null(), 1);
    }

    unsafe fn button_width(&self, button: HWND) -> i32 {
        let text = window_text(button);
        let dc = GetDC(self.window.get());
        let old = SelectObject(dc, self.small.get());
        let mut size = SIZE::default();
        let text: Vec<u16> = text.encode_utf16().collect();
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size);
        SelectObject(dc, old);
        ReleaseDC(self.window.get(), dc);
        size.cx + self.px(28)
    }

    unsafe fn paint(&self) {
        let window = self.window.get();
        let theme = self.theme();
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(window, &mut ps);
        let mut area = RECT::default();
        GetClientRect(window, &mut area);
        // 先画在内存里再一次贴上去，变大变小时不闪。
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, area.right, area.bottom);
        let old = SelectObject(memory, bitmap);
        FillRect(memory, &area, self.back.get());
        let f = self.field_box();
        let focused = GetFocus() == self.input.get();
        let line = if focused { theme.accent } else { theme.line };
        Canvas::new(memory).round(
            Frame {
                x: f.left as f32,
                y: f.top as f32,
                w: (f.right - f.left) as f32,
                h: (f.bottom - f.top) as f32,
            },
            self.px(10) as f32,
            theme.field,
            Some((line, self.px(1) as f32)),
        );
        BitBlt(dc, 0, 0, area.right, area.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
        EndPaint(window, &ps);
    }

    unsafe fn draw_button(&self, item: &DRAWITEMSTRUCT) {
        let theme = self.theme();
        let r = item.rcItem;
        let (w, h) = (r.right as f32, r.bottom as f32);
        let hot = self.hot.get() == item.hwndItem;
        let down = item.itemState & ODS_SELECTED != 0;
        let focused = item.itemState & ODS_FOCUS != 0;
        let memory = CreateCompatibleDC(item.hDC);
        let bitmap = CreateCompatibleBitmap(item.hDC, r.right, r.bottom);
        let old = SelectObject(memory, bitmap);
        FillRect(memory, &r, self.back.get());
        let canvas = Canvas::new(memory);
        let fill = if down || hot { theme.hot } else { theme.field };
        let line = self.px(1) as f32;
        let (text, font, color);
        if item.CtlID as usize == ID_MIC {
            let radius = w.min(h) / 2.0;
            let mode = self.mode.get();
            match mode {
                Mode::Idle => {
                    canvas.disc(w / 2.0, h / 2.0, radius, fill, 255);
                    let edge = if focused { theme.accent } else { theme.line };
                    canvas.ring(w / 2.0, h / 2.0, radius, edge, line);
                    color = theme.text;
                }
                Mode::Listening => {
                    // 外面一圈跟着音量变大变小，让人知道听到了。
                    let inside = radius * 0.72;
                    let level = self.level.get().clamp(0.0, 1.0);
                    canvas.disc(w / 2.0, h / 2.0, inside + (radius - inside) * level, RED, 70);
                    canvas.disc(w / 2.0, h / 2.0, inside, RED, 255);
                    color = 0xffffff;
                }
                Mode::Working => {
                    canvas.disc(w / 2.0, h / 2.0, radius, theme.text, 255);
                    color = theme.back;
                }
            }
            text = if mode == Mode::Idle { "\u{e720}" } else { "\u{e71a}" }.to_string();
            font = self.icons.get();
        } else if item.CtlID as usize == ID_SETUP {
            if down || hot || focused {
                let edge = focused.then_some((theme.accent, line));
                canvas.round(Frame { x: 0.0, y: 0.0, w, h }, self.px(8) as f32, theme.hot, edge);
            }
            text = "\u{e713}".to_string();
            font = self.icons.get();
            color = if hot { theme.text } else { theme.faint };
        } else {
            let edge = if focused { theme.accent } else { theme.line };
            let frame = Frame { x: 0.0, y: 0.0, w, h };
            canvas.round(frame, self.px(8) as f32, fill, Some((edge, line)));
            text = window_text(item.hwndItem);
            font = self.small.get();
            color = theme.text;
        }
        drop(canvas);
        SetBkMode(memory, TRANSPARENT as i32);
        SetTextColor(memory, gdi(color));
        let old_font = SelectObject(memory, font);
        let mut area = r;
        let text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            memory,
            text.as_ptr(),
            text.len() as i32,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(memory, old_font);
        BitBlt(item.hDC, 0, 0, r.right, r.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
    }

    /// 输入框空着时的提示。
    unsafe fn draw_hint(&self) {
        let input = self.input.get();
        if GetWindowTextLengthW(input) > 0 || self.composing.get() {
            return;
        }
        let hint = match self.mode.get() {
            Mode::Idle if self.inside => HINT_CHANGE,
            Mode::Idle => HINT,
            Mode::Listening => HINT_LISTENING,
            Mode::Working => HINT_WORKING,
        };
        let dc = GetDC(input);
        let old = SelectObject(dc, self.font.get());
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, gdi(self.theme().faint));
        let mut r = RECT::default();
        SendMessageW(input, EM_GETRECT, 0, (&raw mut r) as isize);
        let text = wide(hint);
        DrawTextW(dc, text.as_ptr(), -1, &mut r, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, old);
        ReleaseDC(input, dc);
    }

    /// 按状态换按钮的名字。读屏软件读的是这个名字，画出来的是图标。
    unsafe fn show_mode(&self) {
        let name = match self.mode.get() {
            Mode::Idle => "语音输入",
            Mode::Listening => "结束录音",
            Mode::Working => "停止",
        };
        SetWindowTextW(self.mic.get(), wide(name).as_ptr());
        InvalidateRect(self.mic.get(), null(), 0);
        InvalidateRect(self.input.get(), null(), 1);
        if self.mode.get() == Mode::Working {
            SetTimer(self.window.get(), TIMER, 1000, None);
        } else {
            KillTimer(self.window.get(), TIMER);
        }
    }

    /// 刷新展开区。文字没变就不动，免得打断用户选字。
    unsafe fn show_panel(&self) {
        let text = self.panel_text();
        if window_text(self.panel.get()) == text {
            return;
        }
        SendMessageW(self.panel.get(), WM_SETREDRAW, 0, 0);
        SetWindowTextW(self.panel.get(), wide(&text).as_ptr());
        self.layout();
        SendMessageW(self.panel.get(), WM_SETREDRAW, 1, 0);
        // 正在做事时盯着最新的一行，说完以后从头看起。
        let end = if self.step.borrow().is_some() { usize::MAX >> 1 } else { 0 };
        SendMessageW(self.panel.get(), EM_SETSEL, end, end as isize);
        SendMessageW(self.panel.get(), EM_SCROLLCARET, 0, 0);
        InvalidateRect(self.panel.get(), null(), 1);
    }

    unsafe fn set_buttons(&self, list: Vec<(String, Action)>) {
        for (old, _) in self.buttons.take() {
            DestroyWindow(old);
        }
        let module = GetModuleHandleW(null());
        let made = list.into_iter().enumerate().map(|(i, (text, action))| {
            let button = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(&text).as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32,
                0,
                0,
                10,
                10,
                self.window.get(),
                (ID_BUTTON + i) as HMENU,
                module,
                null(),
            );
            subclass(button);
            (button, action)
        });
        let made = made.collect();
        *self.buttons.borrow_mut() = made;
        self.layout();
    }

    unsafe fn take_events(&self) {
        loop {
            let Some(event) = self.queue.lock().unwrap().pop_front() else { return };
            match event {
                Event::Mode(mode) => {
                    if self.mode.get() == Mode::Working && mode == Mode::Idle {
                        self.flash();
                    }
                    // 能录音就是设置好了，教人设置的那段话不用再留着。
                    if mode == Mode::Listening {
                        self.forget_setup();
                    }
                    self.mode.set(mode);
                    if self.inside {
                        shell::set_busy(mode == Mode::Working);
                    }
                    self.level.set(0.0);
                    if mode != Mode::Working {
                        self.step.take();
                    }
                    self.show_mode();
                    self.show_panel();
                }
                Event::Step(text) => {
                    self.step.replace(Some((text, Instant::now())));
                    self.show_panel();
                }
                Event::Progress(text) => {
                    if let Some(step) = &mut *self.step.borrow_mut() {
                        step.0 = text;
                    }
                    self.show_panel();
                }
                Event::Say(text) => {
                    self.step.take();
                    let mut said = self.said.borrow_mut();
                    // 连着按几次语音按钮，同一句提示只留一份。
                    if !said.ends_with(text.trim()) {
                        if !said.is_empty() {
                            said.push_str("\n\n");
                        }
                        said.push_str(text.trim());
                    }
                    drop(said);
                    self.show_panel();
                }
                Event::Clear => {
                    self.said.take();
                    self.set_buttons(Vec::new());
                    self.show_panel();
                }
                Event::Plan(text) => {
                    if *self.plan.borrow() != text {
                        self.plan.replace(text);
                        self.show_panel();
                    }
                }
                // 收起来的时候问了问题，用户要看得到。
                Event::Buttons(list) => {
                    let asks = list.iter().any(|b| matches!(b.1, Action::Answer(..)));
                    self.set_buttons(list);
                    if asks {
                        shell::show_talk();
                        self.flash();
                    }
                }
                Event::Settings => pages::settings(),
                Event::Show => shell::show_talk(),
                Event::Look(looks) => shell::change(&looks.0, &looks.1),
                Event::Quit => {
                    DestroyWindow(self.window.get());
                    return;
                }
                Event::Input(text) => {
                    let input = self.input.get();
                    let old = window_text(input);
                    let text = if old.trim().is_empty() { text } else { format!("{old}{text}") };
                    SetWindowTextW(input, wide(&text.replace('\n', "\r\n")).as_ptr());
                    let end = usize::MAX >> 1;
                    SendMessageW(input, EM_SETSEL, end, end as isize);
                    SetFocus(input);
                }
                Event::Level(level) => {
                    self.level.set(level);
                    InvalidateRect(self.mic.get(), null(), 0);
                }
            }
        }
    }

    /// 正说着“还没有设置”，就清掉。
    unsafe fn forget_setup(&self) {
        // 换模型时也有这个按钮，那是在问问题，要留着。
        let (mut setup, mut asks) = (false, false);
        for (_, action) in self.buttons.borrow().iter() {
            setup |= *action == Action::Settings;
            asks |= matches!(action, Action::Answer(..));
        }
        if setup && !asks {
            self.said.take();
            self.set_buttons(Vec::new());
            self.show_panel();
        }
    }

    /// 发出输入框里的话。
    unsafe fn submit(&self) {
        let text = window_text(self.input.get()).replace("\r\n", "\n");
        let text = text.trim();
        let files = self.files.take();
        if (text.is_empty() && files.is_empty()) || self.mode.get() == Mode::Listening {
            self.files.replace(files);
            return;
        }
        let text = if text.is_empty() { "看看我附上的这些。" } else { text };
        self.hint.take();
        SetWindowTextW(self.input.get(), wide("").as_ptr());
        let asked = |b: &(HWND, Action)| matches!(b.1, Action::Answer(..));
        let answer = self.buttons.borrow().iter().any(asked);
        if self.mode.get() == Mode::Idle || answer {
            // 只留这一次的对话，答过的问题也不留，窗口不会越来越长。
            self.said.take();
            self.set_buttons(Vec::new());
        }
        self.show_panel();
        if !files.is_empty() {
            (self.on)(Command::Files(files));
        }
        (self.on)(Command::Submit(text.to_string()));
    }

    /// 附上几个文件，等用户说要拿它们做什么。
    unsafe fn attach(&self, more: Vec<PathBuf>) {
        let mut files = self.files.borrow_mut();
        for file in more {
            if !files.contains(&file) && files.len() < 20 {
                files.push(file);
            }
        }
        drop(files);
        self.show_panel();
        SetForegroundWindow(self.window.get());
        SetFocus(self.input.get());
    }

    unsafe fn dropped(&self, drop: HDROP) {
        self.attach(file_names(drop));
        DragFinish(drop);
    }

    /// 剪贴板里是文件或者图片就附上，返回真；是文字就让输入框自己贴。
    unsafe fn paste(&self) -> bool {
        const CF_BITMAP: u32 = 2;
        const CF_UNICODETEXT: u32 = 13;
        const CF_HDROP: u32 = 15;
        let has = |kind| IsClipboardFormatAvailable(kind) != 0;
        // 从网页和 Word 里复制文字时也会带着一张图，这时要的是文字。
        let files = has(CF_HDROP);
        if (!files && (has(CF_UNICODETEXT) || !has(CF_BITMAP))) || OpenClipboard(self.window.get()) == 0 {
            return false;
        }
        let got = if files {
            file_names(GetClipboardData(CF_HDROP) as HDROP)
        } else {
            let folder = home().join("pasted");
            let _ = std::fs::create_dir_all(&folder);
            let file = folder.join(format!("{}.png", crate::clock::now()));
            draw::save_png(GetClipboardData(CF_BITMAP), &file).then_some(file).into_iter().collect()
        };
        CloseClipboard();
        if got.is_empty() {
            return false;
        }
        self.attach(got);
        true
    }

    /// 用户在看别的窗口时，任务栏上闪一下：做完了，或者有话要问。
    unsafe fn flash(&self) {
        let window = if self.inside { GetWindow(self.window.get(), GW_OWNER) } else { self.window.get() };
        let front = GetForegroundWindow();
        if front == window || front == self.window.get() {
            return;
        }
        FlashWindowEx(&FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd: window,
            dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
            uCount: 3,
            dwTimeout: 0,
        });
    }

    /// 打的是斜杠命令就在下面列出对得上的。
    unsafe fn typed(&self) {
        let hint = crate::slash::hint(&window_text(self.input.get()));
        if *self.hint.borrow() != hint {
            self.hint.replace(hint);
            self.show_panel();
        }
        self.layout();
    }

    unsafe fn clicked(&self, id: usize) {
        if id == ID_SETUP {
            return pages::settings();
        }
        if id == ID_MIC {
            let command =
                if self.mode.get() == Mode::Working { Command::Stop } else { Command::Mic };
            (self.on)(command);
            SetFocus(self.input.get());
            return;
        }
        let action = self.buttons.borrow().get(id.wrapping_sub(ID_BUTTON)).map(|b| b.1.clone());
        match action {
            Some(Action::Settings) => pages::settings(),
            Some(Action::Reveal(path)) => start_file(&path.to_string_lossy()),
            Some(Action::Back) => {
                self.said.take();
                self.set_buttons(Vec::new());
                self.show_panel();
                (self.on)(Command::Back);
            }
            Some(Action::Answer(question, choice)) => {
                self.said.take();
                self.set_buttons(Vec::new());
                self.show_panel();
                (self.on)(Command::Answer(question, choice));
            }
            None => {}
        }
    }

    /// 按 Tab 在输入框和按钮之间移动。
    unsafe fn next_control(&self, from: HWND, back: bool) {
        let mut order = vec![self.input.get(), self.mic.get(), self.setup.get()];
        order.extend(self.buttons.borrow().iter().map(|b| b.0));
        if IsWindowVisible(self.panel.get()) != 0 {
            order.insert(3, self.panel.get());
        }
        let at = order.iter().position(|c| *c == from).unwrap_or(0);
        let step = if back { order.len() - 1 } else { 1 };
        SetFocus(order[(at + step) % order.len()]);
    }
}

unsafe extern "system" fn window_proc(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(app) = app() else { return DefWindowProcW(window, msg, w, l) };
    match msg {
        WM_CREATE => app.create(window),
        WM_ERASEBKGND => return 1,
        WM_PAINT => app.paint(),
        WM_DRAWITEM => {
            app.draw_button(&*(l as *const DRAWITEMSTRUCT));
            return 1;
        }
        // 只读的文字框用的是 STATIC 这条消息。
        WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
            let (back, brush) = if l as HWND == app.input.get() {
                (app.theme().field, app.field.get())
            } else {
                (app.theme().back, app.back.get())
            };
            SetTextColor(w as HDC, gdi(app.theme().text));
            SetBkColor(w as HDC, gdi(back));
            return brush as LRESULT;
        }
        WM_COMMAND => {
            let (id, code) = (w & 0xffff, (w >> 16) as u32);
            if id == ID_INPUT && code == EN_CHANGE {
                app.typed();
            } else if (id == ID_MIC || id == ID_SETUP || id >= ID_BUTTON) && code == BN_CLICKED {
                app.clicked(id);
            }
        }
        WM_ACTIVATE if w & 0xffff != 0 => {
            SetFocus(app.input.get());
        }
        WM_DROPFILES => app.dropped(w as HDROP),
        WM_TIMER => app.show_panel(),
        WM_EVENTS => app.take_events(),
        WM_SETTINGCHANGE => {
            app.restyle();
            app.layout();
        }
        WM_DPICHANGED => {
            app.dpi.set((w & 0xffff) as i32);
            let r = &*(l as *const RECT);
            SetWindowPos(window, null_mut(), r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
            app.restyle();
            app.layout();
        }
        WM_CLOSE if app.inside => shell::toggle(),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(window, msg, w, l),
    }
    0
}

/// 设置的窗口关了。已经选好模型，就不用再说“还没有设置”。
fn settled() {
    let ready = crate::settings::Settings::load().is_ok_and(|s| s.chat().is_some());
    if let (true, Some(app)) = (ready, app()) {
        unsafe {
            app.forget_setup();
            SetFocus(app.input.get());
        }
    }
}

const OLD_PROC: &str = "xide.proc";

/// 接管一个控件的消息，原来的窗口过程记在它的属性里。
unsafe fn subclass(control: HWND) {
    let old = SetWindowLongPtrW(control, GWLP_WNDPROC, control_proc as *const () as isize);
    SetPropW(control, wide(OLD_PROC).as_ptr(), old as HANDLE);
}

unsafe extern "system" fn control_proc(control: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let old: WNDPROC = std::mem::transmute(GetPropW(control, wide(OLD_PROC).as_ptr()));
    let pass = || CallWindowProcW(old, control, msg, w, l);
    let Some(app) = app() else { return pass() };
    let is_input = control == app.input.get();
    let is_button = !is_input && control != app.panel.get();
    let held = |key: u16| GetKeyState(key as i32) < 0;
    match msg {
        WM_KEYDOWN if w == VK_TAB as usize => {
            app.next_control(control, held(VK_SHIFT));
            return 0;
        }
        WM_KEYDOWN if w == VK_RETURN as usize && is_input && !held(VK_SHIFT) => {
            app.submit();
            return 0;
        }
        WM_KEYDOWN if w == VK_RETURN as usize && is_button => {
            SendMessageW(control, BM_CLICK, 0, 0);
            return 0;
        }
        WM_KEYDOWN if w == VK_ESCAPE as usize => {
            // 录音时按 Esc 是不要了，和再按一次按钮不一样。
            if !app.files.take().is_empty() {
                app.show_panel();
            } else if app.mode.get() != Mode::Idle {
                (app.on)(Command::Stop);
            } else if app.inside {
                shell::toggle();
            }
            return 0;
        }
        WM_KEYDOWN if w == 'A' as usize && held(VK_CONTROL) && !is_button => {
            SendMessageW(control, EM_SETSEL, 0, -1);
            return 0;
        }
        WM_DROPFILES => {
            app.dropped(w as HDROP);
            return 0;
        }
        WM_PASTE if is_input && app.paste() => return 0,
        WM_KEYDOWN if w == VK_F2 as usize && app.inside => {
            shell::toggle();
            return 0;
        }
        // 上面处理过的键还会再来一条字符消息，不能让它进到文字里，也不要响。
        WM_CHAR if w == 9 || w == 27 || w == 1 => return 0,
        WM_CHAR if w == 13 && (is_button || !held(VK_SHIFT)) => return 0,
        WM_IME_STARTCOMPOSITION if is_input => {
            app.composing.set(true);
            InvalidateRect(control, null(), 1);
        }
        WM_IME_ENDCOMPOSITION if is_input => {
            app.composing.set(false);
            InvalidateRect(control, null(), 1);
        }
        WM_PAINT if is_input => {
            let r = pass();
            app.draw_hint();
            return r;
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            let r = pass();
            if is_input {
                InvalidateRect(app.window.get(), null(), 0);
            }
            return r;
        }
        // 按钮整块自己画，不用先擦，免得闪。
        WM_ERASEBKGND if is_button => return 1,
        WM_MOUSEMOVE if is_button && app.hot.get() != control => {
            app.hot.set(control);
            InvalidateRect(control, null(), 0);
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: control,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE if is_button => {
            app.hot.set(null_mut());
            InvalidateRect(control, null(), 0);
        }
        WM_NCDESTROY => {
            RemovePropW(control, wide(OLD_PROC).as_ptr());
        }
        _ => {}
    }
    pass()
}

unsafe fn file_names(drop: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
    let name = |i| {
        let mut text = vec![0u16; DragQueryFileW(drop, i, null_mut(), 0) as usize + 1];
        let n = DragQueryFileW(drop, i, text.as_mut_ptr(), text.len() as u32);
        String::from_utf16_lossy(&text[..n as usize]).into()
    };
    (0..count).map(name).collect()
}

unsafe fn window_text(window: HWND) -> String {
    let len = GetWindowTextLengthW(window);
    let mut text = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
    String::from_utf16_lossy(&text[..n as usize])
}

/// 试深色时不用去改系统的设置。
fn given_theme() -> Option<bool> {
    std::env::var_os("XIDE_THEME").map(|t| t == "dark")
}

unsafe fn system_is_dark() -> bool {
    if let Some(dark) = given_theme() {
        return dark;
    }
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    RegGetValueW(
        HKEY_CURRENT_USER,
        wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
        wide("AppsUseLightTheme").as_ptr(),
        RRF_RT_REG_DWORD,
        null_mut(),
        (&raw mut light).cast(),
        &mut size,
    );
    light == 0
}

/// 图标字体在 Windows 11 和 10 上名字不同。没有的字体会被悄悄换成别的，所以要问实际选中的是哪个。
unsafe fn has_font(face: &str) -> bool {
    let dc = GetDC(null_mut());
    let font = CreateFontW(16, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, wide(face).as_ptr());
    let old = SelectObject(dc, font);
    let mut name = [0u16; 64];
    let n = GetTextFaceW(dc, name.len() as i32, name.as_mut_ptr());
    SelectObject(dc, old);
    DeleteObject(font);
    ReleaseDC(null_mut(), dc);
    String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize]) == face
}

/// 用浏览器打开。只认本机和网页地址，别的一律不打开：地址来自模型写的应用。
fn open(url: &str) {
    if url.starts_with("http://") || url.starts_with("https://") {
        start_file(url);
    }
}

/// 和双击一样打开。
fn start_file(what: &str) {
    let (open, what) = (wide("open"), wide(what));
    unsafe {
        ShellExecuteW(null_mut(), open.as_ptr(), what.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}
