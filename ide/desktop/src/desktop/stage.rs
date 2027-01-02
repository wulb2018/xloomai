//! The delivered program's own window, with an ordinary title bar. The editor is
//! a small window it owns. The line at the bottom brings that window up or puts
//! it away. Closing this window ends the program. The page inside can exchange
//! packets with the program's own tools only, never with the editor.
use super::*;
use std::cell::Cell;
use windows_sys::Win32::Graphics::Dwm::*;

const SITE: &str = "https://app.x/";
/// Height of the line below the page, in the shell's logical pixels.
const BAR: i32 = 30;
/// The page's request limit plus the packet around it.
const PACKET: usize = 1_200_000;

static STAGE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, PartialEq)]
struct Look {
    title: String,
    width: i32,
    height: i32,
    resizable: bool,
}

impl Look {
    fn read(v: &Value) -> Self {
        let size =
            |key: &str, usual, low, high| v[key].as_i64().unwrap_or(usual).clamp(low, high) as i32;
        Self {
            title: v["title"].as_str().unwrap_or("X").to_owned(),
            width: size("width", 434, 240, 1600),
            height: size("height", 490, 200, 1100),
            resizable: v["resizable"] != false,
        }
    }

    fn style(&self) -> u32 {
        let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
        if self.resizable {
            style
        } else {
            style & !(WS_THICKFRAME | WS_MAXIMIZEBOX)
        }
    }
}

thread_local! {
    static FRAME: RefCell<Option<ICoreWebView2Controller>> = const {RefCell::new(None)};
    static ASSETS: RefCell<Value> = const {RefCell::new(Value::Null)};
    static LOOK: RefCell<Option<Look>> = const {RefCell::new(None)};
    // Events that arrive before the shell page can read them. None once it can.
    static EARLY: RefCell<Option<Vec<Value>>> = const {RefCell::new(Some(Vec::new()))};
    static WORKING: Cell<bool> = const {Cell::new(false)};
    static ASKED: Cell<bool> = const {Cell::new(false)};
    // The user put the small window somewhere. Leave it there until it goes away.
    static MOVED: Cell<bool> = const {Cell::new(false)};
}

pub(super) fn window() -> Option<HWND> {
    let h = STAGE.load(Ordering::Acquire);
    (h != 0).then_some(h as HWND)
}

fn palette() -> HWND {
    WINDOW.load(Ordering::Acquire) as HWND
}

fn frame() -> Option<ICoreWebView2Controller> {
    FRAME.with_borrow(Clone::clone)
}

unsafe fn work_area(h: HWND) -> RECT {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut monitor);
    monitor.rcWork
}

/// As large as the program asks for, or as the screen allows. A little above
/// the middle, so the small window usually fits below.
unsafe fn arrange(h: HWND, look: &Look) {
    let dpi = GetDpiForWindow(h).max(96);
    let px = |x: i32| (x * dpi as i32 + 48) / 96;
    let mut r = RECT {
        right: px(look.width),
        bottom: px(look.height + BAR),
        ..Default::default()
    };
    AdjustWindowRectExForDpi(&mut r, look.style(), 0, WS_EX_APPWINDOW, dpi);
    let work = work_area(h);
    let width = (r.right - r.left).min(work.right - work.left);
    let height = (r.bottom - r.top).min(work.bottom - work.top);
    let x = if hidden() {
        -30000
    } else {
        work.left + (work.right - work.left - width) / 2
    };
    let y = work.top + (work.bottom - work.top - height) / 3;
    SetWindowPos(
        h,
        null_mut(),
        x,
        y,
        width,
        height,
        SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
    );
}

/// The same light colours as the small window. Older systems keep their own.
unsafe fn dress(h: HWND) {
    for (what, colour) in [
        (DWMWA_CAPTION_COLOR, 0x00ff_f8f5_u32),
        (DWMWA_TEXT_COLOR, 0x003b_1b15),
        (DWMWA_BORDER_COLOR, 0x00ec_d1c6),
    ] {
        DwmSetWindowAttribute(h, what as u32, (&raw const colour).cast(), 4);
    }
}

pub(super) unsafe fn open(class: &[u16], look: &Value) -> HWND {
    let look = Look::read(look);
    let module = GetModuleHandleW(null());
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(procedure),
        hInstance: module,
        hIcon: LoadIconW(module, 1 as _),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: GetSysColorBrush(COLOR_WINDOW),
        lpszClassName: class.as_ptr(),
        ..Default::default()
    });
    let h = CreateWindowExW(
        WS_EX_APPWINDOW,
        class.as_ptr(),
        instance::wide(&look.title).as_ptr(),
        look.style(),
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        look.width,
        look.height,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if h.is_null() {
        return h;
    }
    STAGE.store(h as usize, Ordering::Release);
    dress(h);
    arrange(h, &look);
    LOOK.set(Some(look));
    ShowWindow(h, if hidden() { SW_SHOWNOACTIVATE } else { SW_SHOW });
    if !hidden() {
        SetForegroundWindow(h);
    }
    h
}

/// A new version may have another title or size. A size the user chose stays.
unsafe fn restyle(h: HWND, look: Look) {
    let Some(old) = LOOK.replace(Some(look.clone())).filter(|old| *old != look) else {
        return;
    };
    SetWindowTextW(h, instance::wide(&look.title).as_ptr());
    let kept = GetWindowLongPtrW(h, GWL_STYLE) as u32 & (WS_VISIBLE | WS_MAXIMIZE | WS_MINIMIZE);
    SetWindowLongPtrW(h, GWL_STYLE, (look.style() | kept) as isize);
    if (old.width, old.height) != (look.width, look.height) && IsZoomed(h) == 0 && IsIconic(h) == 0
    {
        arrange(h, &look);
    }
}

/// Where the small window goes while the user has not moved it: below this one,
/// or over its lower edge when the screen ends there.
pub(super) unsafe fn beside(width: i32, height: i32) -> Option<(i32, i32)> {
    let h = window().filter(|_| !MOVED.get())?;
    let mut r = RECT::default();
    GetWindowRect(h, &mut r);
    let area = work_area(h);
    let x = r.left + (r.right - r.left - width) / 2;
    let x = if hidden() {
        -30000
    } else {
        x.min(area.right - width).max(area.left)
    };
    let gap = 8 * GetDpiForWindow(h).max(96) as i32 / 96;
    Some((x, (r.bottom - gap).min(area.bottom - height).max(area.top)))
}

pub(super) fn moved() {
    MOVED.set(true);
}

unsafe fn place_palette() {
    let h = palette();
    MOVED.set(false);
    let mut r = RECT::default();
    GetWindowRect(h, &mut r);
    if let Some((x, y)) = beside(r.right - r.left, r.bottom - r.top) {
        SetWindowPos(
            h,
            null_mut(),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Bring the small window up without taking the keyboard away.
pub(super) unsafe fn uncover() {
    if window().is_some() && IsWindowVisible(palette()) == 0 {
        place_palette();
        ShowWindow(palette(), SW_SHOWNOACTIVATE);
    }
}

/// Something the user should see, also while they work in another program.
pub(super) unsafe fn raise() {
    let Some(h) = window() else {
        return;
    };
    uncover();
    let front = GetForegroundWindow();
    if !hidden() && front != h && front != palette() {
        FlashWindowEx(&FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd: h,
            dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
            ..Default::default()
        });
    }
}

pub(super) unsafe fn tuck() {
    if window().is_some() {
        tray::command(palette(), "minimize");
    }
}

/// The line at the bottom, or F2 in either window.
unsafe fn toggle() {
    let h = palette();
    if IsWindowVisible(h) != 0 {
        tuck();
        return;
    }
    place_palette();
    ShowWindow(h, if hidden() { SW_SHOWNOACTIVATE } else { SW_SHOW });
    if !hidden() {
        SetForegroundWindow(h);
    }
}

pub(super) fn working(on: bool) {
    if window().is_some() && WORKING.replace(on) != on {
        receive(json!({"event":"working","on":on}));
    }
}

pub(super) fn receive(mut event: Value) {
    let Some(h) = window() else {
        return;
    };
    let early = EARLY.with_borrow_mut(|early| match early {
        Some(list) => {
            list.push(event.take());
            true
        }
        None => false,
    });
    if early {
        return;
    }
    if event["event"] == "open" {
        ASSETS.set(event["pages"].take());
        let look = Look::read(&event["look"]);
        // SAFETY: the window belongs to this thread and is still open.
        unsafe { restyle(h, look) };
    } else if event["event"] == "state" {
        ASSETS.take();
    }
    if let Some(web) = frame().and_then(|c| unsafe { c.CoreWebView2() }.ok()) {
        let _ = unsafe { web.PostWebMessageAsJson(&HSTRING::from(event.to_string())) };
    }
}

unsafe fn message(raw: &str, tx: &Sender<Value>) {
    if raw.len() > PACKET {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    match v["op"].as_str() {
        Some("ready") => {
            for event in EARLY.take().unwrap_or_default() {
                receive(event);
            }
        }
        Some("toggle") => toggle(),
        Some("call") => {
            let request = json!({
                "op":"stageCall", "generation":v["generation"], "number":v["number"], "payload":v["payload"]
            });
            if tx.send(request).is_err() {
                receive(json!({
                    "event":"reply", "generation":v["generation"],
                    "reply":{"id":v["number"],"error":x_ide_text::t!("桌面服务已经停止，请重新打开软件。")}
                }));
            }
        }
        Some("error") => {
            let _ =
                tx.send(json!({"op":"stageError","generation":v["generation"],"text":v["text"]}));
        }
        _ => {}
    }
}

unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(h).max(96) as i32;
            let info = &mut *(l as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT {
                x: 240 * dpi / 96,
                y: 200 * dpi / 96,
            };
        }
        WM_CLOSE => {
            // What is written so far stays. The user should still know.
            if w != REPLACED && WORKING.get() {
                if ASKED.replace(true) {
                    return 0;
                }
                let answer = MessageBoxW(
                    h,
                    instance::wide(x_ide_text::t!("正在改这个软件，现在关掉就停在一半，下次可以接着说。要关掉吗？")).as_ptr(),
                    instance::wide(x_ide_text::t!("还没有改完")).as_ptr(),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                );
                ASKED.set(false);
                if answer != IDYES {
                    return 0;
                }
            }
            DestroyWindow(h);
        }
        WM_DESTROY => {
            // The owned windows are gone with this one.
            if let Some(c) = FRAME.take() {
                let _ = c.Close();
            }
            PostQuitMessage(0);
        }
        SUMMON => {
            // Another start of this program found it already open.
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            if !hidden() {
                SetForegroundWindow(h);
            }
        }
        _ if window_event(h, msg, w, l, frame) => {
            if msg == WM_SETFOCUS {
                receive(json!({"event":"focus"}));
            }
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}

const SITE_ROOT: Site = Site {
    origin: SITE,
    files: &[
        (
            "channel.js",
            "text/javascript",
            include_bytes!("../../ui/channel.js"),
        ),
        ("", "text/html", include_bytes!("../../ui/stage.html")),
        (
            "stage.js",
            "text/javascript",
            include_bytes!("../../ui/stage.js"),
        ),
    ],
    frame: include_str!("../../ui/frame.js"),
};

const SITE_EN: Site = Site {
    origin: SITE,
    files: &[
        (
            "channel.js",
            "text/javascript",
            include_bytes!("../../ui/en/channel.js"),
        ),
        ("", "text/html", include_bytes!("../../ui/en/stage.html")),
        (
            "stage.js",
            "text/javascript",
            include_bytes!("../../ui/en/stage.js"),
        ),
    ],
    frame: include_str!("../../ui/en/frame.js"),
};

unsafe fn attach(
    h: HWND,
    env: &ICoreWebView2Environment,
    c: ICoreWebView2Controller,
    tx: Sender<Value>,
) -> windows::core::Result<()> {
    let web = c.CoreWebView2()?;
    let site = if crate::language::english() { &SITE_EN } else { &SITE_ROOT };
    site.bind(
        env,
        &web,
        |name| ASSETS.with_borrow(|assets| assets[name].as_str().unwrap_or("").to_owned()),
        move |_, raw| {
            message(&raw, &tx);
            Ok(())
        },
    )?;
    fit(h, &c)?;
    c.SetIsVisible(true)?;
    FRAME.set(Some(c.clone()));
    if GetForegroundWindow() == h {
        c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
    }
    web.Navigate(&HSTRING::from(SITE))
}

/// Give the window its page. Both windows share one browser and its profile.
pub(super) unsafe fn create(env: &ICoreWebView2Environment, tx: Sender<Value>) {
    let Some(h) = window() else {
        return;
    };
    let source = env.clone();
    let result = env.CreateCoreWebView2Controller(
        Handle(h),
        &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |err, c| {
            if let Some(c) = c {
                if let Err(e) = attach(h, &source, c, tx.clone()) {
                    fatal(h, e);
                }
            } else {
                fatal(h, format!("{err:?}"));
            }
            Ok(())
        })),
    );
    if let Err(e) = result {
        fatal(h, e);
    }
}
