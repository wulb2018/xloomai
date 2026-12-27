//! A second top-level window on the same STA. The untrusted document can only
//! exchange page packets with the editor, never call the command dispatcher.
use super::*;

pub(super) const SITE: &str = "https://preview.x/";

struct Window {
    id: u64,
    handle: HWND,
    controller: Option<ICoreWebView2Controller>,
}
thread_local! {
    static CURRENT: RefCell<Option<Window>> = const {RefCell::new(None)};
}

fn handle(id: u64) -> Option<HWND> {
    CURRENT.with_borrow(|win| win.as_ref().filter(|w| w.id == id).map(|w| w.handle))
}
fn controller(h: HWND) -> Option<ICoreWebView2Controller> {
    CURRENT.with_borrow(|win| win.as_ref().filter(|w| w.handle == h)?.controller.clone())
}

pub(super) unsafe fn dismiss() {
    let h = CURRENT.with_borrow(|win| win.as_ref().map(|w| w.handle));
    if let Some(h) = h {
        DestroyWindow(h);
    }
}

unsafe fn activate(h: HWND) {
    if !hidden() {
        if IsIconic(h) != 0 || IsWindowVisible(h) == 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
}

pub(super) unsafe fn command(v: &Value) {
    let Some(h) = v["windowId"].as_u64().and_then(handle) else {
        return;
    };
    match v["op"].as_str() {
        Some("viewFocus") => activate(h),
        Some("viewEditor") => {
            let editor = WINDOW.load(Ordering::Acquire) as HWND;
            tray(editor, NIM_DELETE);
            activate(editor);
        }
        Some("viewClose") => {
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
        Some("viewReply") => {
            if let Some(c) = controller(h) {
                let data = HSTRING::from(v["reply"].to_string());
                if c.CoreWebView2()
                    .and_then(|web| web.PostWebMessageAsJson(&data))
                    .is_err()
                {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            }
        }
        _ => {}
    }
}

unsafe fn fit(h: HWND, c: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let mut r = RECT::default();
    GetClientRect(h, &mut r);
    c.SetBounds(Bounds {
        left: 0,
        top: 0,
        right: r.right,
        bottom: r.bottom,
    })
}

unsafe extern "system" fn procedure(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            if CURRENT.with_borrow(|win| win.as_ref().is_some_and(|win| win.handle == h)) {
                if let Some(win) = CURRENT.take() {
                    if let Some(c) = win.controller {
                        let _ = c.Close();
                    }
                    post(json!({"event":"viewClosed","windowId":win.id}));
                }
            }
        }
        WM_SIZE if w != SIZE_MINIMIZED as usize => {
            if let Some(c) = controller(h) {
                let _ = fit(h, &c);
            }
        }
        WM_MOVE => {
            if let Some(c) = controller(h) {
                let _ = c.NotifyParentWindowPositionChanged();
            }
        }
        WM_SETFOCUS => {
            if let Some(c) = controller(h) {
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
        WM_DPICHANGED => {
            let r = *(l as *const RECT);
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}

unsafe fn attach(
    id: u64,
    h: HWND,
    env: &ICoreWebView2Environment,
    c: &ICoreWebView2Controller,
    assets: Value,
) -> windows::core::Result<()> {
    let web = c.CoreWebView2()?;
    restrict(env, &web, Some(assets))?;
    let mut token = 0;
    web.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(a) = args else { return Ok(()) };
            if handle(id) != Some(h) || text(|p| a.Source(p)) != SITE {
                return Ok(());
            }
            let raw = text(|p| a.WebMessageAsJson(p));
            if raw.len() <= 1_048_576 {
                if let Ok(packet) = serde_json::from_str::<Value>(&raw) {
                    post(json!({"event":"viewPacket","windowId":id,"packet":packet}));
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    fit(h, c)?;
    c.SetIsVisible(true)?;
    web.Navigate(&HSTRING::from(SITE))
}

unsafe fn create(
    owner: HWND,
    parent: &ICoreWebView2,
    id: u64,
    page: &Value,
    assets: Value,
) -> windows::core::Result<()> {
    let env = parent.cast::<ICoreWebView2_2>()?.Environment()?;
    let module = GetModuleHandleW(null());
    let class = w!("xloom.studio.preview");
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(procedure),
        hInstance: module,
        hIcon: LoadIconW(module, 1 as _),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: GetSysColorBrush(COLOR_WINDOW),
        lpszClassName: class,
        ..Default::default()
    });
    let look = &page["look"];
    let mut style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    if look["resizable"] == false {
        style &= !(WS_THICKFRAME | WS_MAXIMIZEBOX);
    }
    let dpi = GetDpiForWindow(owner).max(96);
    let px = |x: i32| (x * dpi as i32 + 48) / 96;
    let mut r = RECT {
        right: px(look["width"].as_i64().unwrap_or(434).clamp(240, 1600) as i32),
        bottom: px(look["height"].as_i64().unwrap_or(490).clamp(200, 1100) as i32),
        ..Default::default()
    };
    AdjustWindowRectExForDpi(&mut r, style, 0, WS_EX_APPWINDOW, dpi);
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(
        MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    );
    let work = monitor.rcWork;
    let width = (r.right - r.left).min(work.right - work.left);
    let height = (r.bottom - r.top).min(work.bottom - work.top);
    let mut main = RECT::default();
    GetWindowRect(owner, &mut main);
    let gap = px(12);
    let x = if hidden() {
        -30000
    } else if main.right + gap + width <= work.right {
        main.right + gap
    } else {
        (main.left - gap - width).max(work.left)
    };
    let y = main.top.clamp(work.top, work.bottom - height);
    let title = look["title"].as_str().unwrap_or("应用");
    let prefix = if page["parallel"].is_number() {
        "并行预览"
    } else {
        "预览"
    };
    let label = HSTRING::from(format!("X {prefix} · {title}    F2 返回编辑"));
    let h = CreateWindowExW(
        WS_EX_APPWINDOW,
        class,
        label.as_ptr(),
        style,
        x,
        y,
        width,
        height,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if h.is_null() {
        return Err(windows::core::Error::from_thread());
    }
    CURRENT.set(Some(Window {
        id,
        handle: h,
        controller: None,
    }));
    let source = env.clone();
    let mut snapshot = Some(assets);
    env.CreateCoreWebView2Controller(
        Handle(h),
        &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |_, c| {
            if handle(id) != Some(h) {
                if let Some(c) = c {
                    let _ = c.Close();
                }
                return Ok(());
            }
            if let Some(c) = c {
                if attach(id, h, &source, &c, snapshot.take().unwrap_or_default()).is_ok()
                    && handle(id) == Some(h)
                {
                    CURRENT.with_borrow_mut(|win| {
                        if let Some(w) = win {
                            w.controller = Some(c);
                        }
                    });
                    ShowWindow(h, if hidden() { SW_SHOWNOACTIVATE } else { SW_SHOW });
                    return Ok(());
                }
                let _ = c.Close();
            }
            failed(id);
            Ok(())
        })),
    )
}

unsafe fn failed(id: u64) {
    post(json!({"event":"viewClosed","windowId":id,"failed":true}));
    if let Some(h) = handle(id) {
        PostMessageW(h, WM_CLOSE, 0, 0);
    }
}

pub(super) unsafe fn open(owner: HWND, parent: &ICoreWebView2, page: &Value, assets: Value) -> u64 {
    // Studio reserves 1 for the editor. Its document generations span restarts.
    let Some(id) = page["document"]["id"].as_u64().filter(|id| *id > 1) else {
        return 0;
    };
    if create(owner, parent, id, page, assets).is_err() {
        failed(id);
    }
    id
}
