//! Windows-only adapter. WebView2 stays on the STA. Worker threads only enqueue data.
mod preview;
use crate::bridge;
use base64::prelude::{Engine, BASE64_STANDARD};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::Sender,
        Mutex,
    },
};
use webview2_com::{
    take_pwstr, CapturePreviewCompletedHandler, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
};
use windows::{
    core::{Interface, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{HWND as Handle, RECT as Bounds},
        System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET},
        UI::Shell::SHCreateMemStream,
    },
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::{HiDpi::*, Input::KeyboardAndMouse::ReleaseCapture, Shell::*, WindowsAndMessaging::*},
    },
};

const HOME: &str = "https://studio.x/";
const DELIVER: u32 = WM_APP + 1;
const TRAY: u32 = WM_APP + 2;
const DRAG: u32 = WM_APP + 3;
fn hidden() -> bool {
    std::env::var_os("X_STUDIO_HIDDEN").is_some() && std::env::var_os("X_STUDIO_HOME").is_some()
}
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static EVENTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
thread_local! {
    static PAGES: RefCell<Value> = const {RefCell::new(Value::Null)};
    static VIEW: RefCell<Option<ICoreWebView2Controller>> = const {RefCell::new(None)};
}

pub fn post(event: Value) {
    EVENTS.lock().unwrap().push(event);
    unsafe {
        PostMessageW(WINDOW.load(Ordering::Acquire) as HWND, DELIVER, 0, 0);
    }
}

unsafe fn png(stream: &IStream) -> windows::core::Result<String> {
    let mut info = STATSTG::default();
    stream.Stat(&mut info, STATFLAG_NONAME)?;
    if info.cbSize > 625_000 {
        return Ok(String::new());
    }
    stream.Seek(0, STREAM_SEEK_SET, None)?;
    let mut bytes = vec![0; info.cbSize as usize];
    let mut count = 0;
    stream
        .Read(
            bytes.as_mut_ptr().cast(),
            bytes.len() as u32,
            Some(&mut count),
        )
        .ok()?;
    bytes.truncate(count as usize);
    Ok(BASE64_STANDARD.encode(bytes))
}

unsafe fn capture(ticket: u64, document: Value) -> windows::core::Result<()> {
    let (Some(c), Some(stream)) = (VIEW.with(|v| v.borrow().clone()), SHCreateMemStream(None))
    else {
        return Err(windows::core::Error::from_thread());
    };
    let image = stream.clone();
    let complete = CapturePreviewCompletedHandler::create(Box::new(move |status| {
        let data = status.and_then(|_| png(&image)).unwrap_or_default();
        post(json!({"event":"captured","data":data,"ticket":ticket,"document":document}));
        Ok(())
    }));
    c.CoreWebView2()?.CapturePreview(
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
        &stream,
        &complete,
    )
}

unsafe fn fatal(h: HWND, reason: impl std::fmt::Display) {
    let text: Vec<u16> = format!("无法启动 X 桌面窗口。请检查 WebView2。\n{reason}\0")
        .encode_utf16()
        .collect();
    MessageBoxW(h, text.as_ptr(), w!("X"), MB_ICONERROR);
    PostMessageW(h, WM_CLOSE, 0, 0);
}

unsafe fn tray(h: HWND, action: u32) -> bool {
    let mut n = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: TRAY,
        hIcon: LoadIconW(GetModuleHandleW(null()), 1 as _),
        ..Default::default()
    };
    for (out, c) in n.szTip.iter_mut().zip("X".encode_utf16()) {
        *out = c;
    }
    Shell_NotifyIconW(action, &n) != 0
}

unsafe fn resize(h: HWND, width: i32, height: i32) {
    let dpi = GetDpiForWindow(h).max(96) as i32;
    let px = |x| (x * dpi + 48) / 96;
    let mut r = RECT::default();
    GetWindowRect(h, &mut r);
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut monitor);
    let area = monitor.rcWork;
    let width = px(width.clamp(240, 1640)).min(area.right - area.left);
    let work_height = area.bottom - area.top;
    let height = px(height.clamp(74, work_height.max(74))).min(work_height);
    let x = if hidden() {
        -30000
    } else {
        r.left.clamp(area.left, area.right - width)
    };
    let y = r.top.clamp(area.top, area.bottom - height);
    SetWindowPos(
        h,
        null_mut(),
        x,
        y,
        width,
        height,
        SWP_NOACTIVATE | SWP_NOZORDER,
    );
    let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, px(40), px(40));
    if SetWindowRgn(h, region, 1) == 0 {
        DeleteObject(region);
    }
}

unsafe extern "system" fn window_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let controller = || VIEW.with_borrow(Clone::clone);
    match msg {
        WM_SIZE if w != SIZE_MINIMIZED as usize => {
            if let Some(c) = controller() {
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                let _ = c.SetBounds(Bounds {
                    left: 0,
                    top: 0,
                    right: r.right,
                    bottom: r.bottom,
                });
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
            post(json!({"event":"dpi"}));
        }
        WM_MOVE => {
            if let Some(c) = controller() {
                let _ = c.NotifyParentWindowPositionChanged();
            }
        }
        WM_SETFOCUS => {
            if let Some(c) = controller() {
                let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
        WM_CLOSE => {
            DestroyWindow(h);
        }
        WM_DESTROY => {
            preview::dismiss();
            tray(h, NIM_DELETE);
            if let Some(c) = VIEW.take() {
                let _ = c.Close();
            }
            PostQuitMessage(0);
        }
        TRAY if matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP) => {
            tray(h, NIM_DELETE);
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
        DRAG => {
            ReleaseCapture();
            SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
        }
        DELIVER => {
            if let Some(c) = controller() {
                let events = std::mem::take(&mut *EVENTS.lock().unwrap());
                if let Ok(web) = c.CoreWebView2() {
                    for mut e in events {
                        if e["event"] == "unmount" {
                            preview::dismiss();
                            PAGES.take();
                        }
                        if e["event"] == "screen" && e["page"]["pages"].is_object() {
                            preview::dismiss();
                            let assets = e["page"]["pages"].take();
                            if e["page"]["separate"] == true {
                                PAGES.take();
                                let id = preview::open(h, &web, &e["page"], assets);
                                e["page"]["windowId"] = json!(id);
                            } else {
                                PAGES.set(assets);
                            }
                        }
                        let _ = web.PostWebMessageAsJson(&HSTRING::from(e.to_string()));
                    }
                }
            }
        }
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}

unsafe fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    if read(&mut p).is_ok() {
        take_pwstr(p)
    } else {
        String::new()
    }
}

// Both shells deny navigation, downloads and access to external resources.
// A separate controller has immutable assets and no route to the IDE bundle.
unsafe fn restrict(
    env: &ICoreWebView2Environment,
    web: &ICoreWebView2,
    assets: Option<Value>,
) -> windows::core::Result<()> {
    let site = if assets.is_some() {
        preview::SITE
    } else {
        HOME
    };
    let settings = web.Settings()?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetIsStatusBarEnabled(false)?;
    settings.SetIsZoomControlEnabled(false)?;
    settings.SetAreDefaultScriptDialogsEnabled(false)?;
    settings.SetIsWebMessageEnabled(true)?;
    let extended: ICoreWebView2Settings4 = settings.cast()?;
    extended.SetIsGeneralAutofillEnabled(false)?;
    extended.SetIsPasswordAutosaveEnabled(false)?;
    extended.SetAreBrowserAcceleratorKeysEnabled(false)?;
    let mut token = 0;
    let env = env.clone();
    let resources: ICoreWebView2_22 = web.cast()?;
    resources.AddWebResourceRequestedFilterWithRequestSourceKinds(
        windows::core::w!("*"),
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    )?;
    web.add_WebResourceRequested(&WebResourceRequestedEventHandler::create(Box::new(move |_,a|{
        let Some(a)=a else {return Ok(())};
        let uri=text(|p|a.Request()?.Uri(p));
        if let Some(path)=uri.strip_prefix("https://page.x/"){
            let name=if path.is_empty() {"index.html"} else {path};
            let (mime, data)=if name=="__bridge.js"{
                ("text/javascript",include_str!("../ui/frame.js").to_owned())
            }else{
                let body=if let Some(snapshot)=&assets {
                    snapshot[name].as_str().unwrap_or("").to_owned()
                } else {
                    PAGES.with(|assets| assets.borrow()[name].as_str().unwrap_or("").to_owned())
                };
                match name.rsplit('.').next().unwrap_or("") {
                    "html"=>("text/html",format!("<!doctype html><meta charset=utf-8><script src=\"/__bridge.js\"></script>{body}")),
                    "js"=>("text/javascript",body),
                    "css"=>("text/css",body),
                    "svg"=>("image/svg+xml",body),
                    "json"=>("application/json",body),
                    _=>("text/plain",String::new()),
                }
            };
            let headers=format!("Content-Type: {mime}; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; img-src https://page.x data:; style-src https://page.x 'unsafe-inline'; script-src https://page.x; base-uri 'none'; form-action 'none'; frame-ancestors {site}; sandbox allow-scripts");
            let (status,label)=if data.is_empty(){(404,"Not Found")}else{(200,"OK")};
            return a.SetResponse(&env.CreateWebResourceResponse(SHCreateMemStream(Some(data.as_bytes())).as_ref(),status,&HSTRING::from(label),&HSTRING::from(headers))?)
        }
        let (mime,data):(&str,&[u8])=if assets.is_some() {
            match uri.strip_prefix(site) {
                Some("") => ("text/html",include_bytes!("../ui/preview.html")),
                Some("preview.js") => ("text/javascript",include_bytes!("../ui/preview.js")),
                _ => ("text/plain",b""),
            }
        } else {
            match uri.strip_prefix(site) {
                Some("") => ("text/html",include_bytes!("../ui/index.html")),
                Some("main.css") => ("text/css",include_bytes!("../ui/main.css")),
                Some("dictation.js") => ("text/javascript",include_bytes!("../../controller/dictation.js")),
                Some("main.js") => ("text/javascript",include_bytes!("../ui/main.js")),
                Some("settings.js") => ("text/javascript",include_bytes!("../ui/settings.js")),
                Some("mark.svg") => ("image/svg+xml",include_bytes!("../mark.svg")),
                Some("motion.svg") => ("image/svg+xml",include_bytes!("../motion.svg")),
                _ => ("text/plain",b""),
            }
        };
        let headers=format!("Content-Type: {mime}; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; img-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-src https://page.x; base-uri 'none'; form-action 'none'; frame-ancestors 'none'");
        let (status,label)=if data.is_empty(){(404,"Not Found")}else{(200,"OK")};
        a.SetResponse(&env.CreateWebResourceResponse(SHCreateMemStream(Some(data)).as_ref(),status,&HSTRING::from(label),&HSTRING::from(headers))?)
    })),&mut token)?;
    web.add_NavigationStarting(
        &NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(a) = args {
                if text(|p| a.Uri(p)) != site {
                    a.SetCancel(true)?;
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    web.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(|_, a| {
            a.map_or(Ok(()), |a| a.SetHandled(true))
        })),
        &mut token,
    )?;
    web.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(|_, a| {
            a.map_or(Ok(()), |a| a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
        })),
        &mut token,
    )?;
    let browser: ICoreWebView2_4 = web.cast()?;
    browser.add_DownloadStarting(
        &DownloadStartingEventHandler::create(Box::new(|_, a| {
            a.map_or(Ok(()), |a| a.SetCancel(true))
        })),
        &mut token,
    )?;
    Ok(())
}

unsafe fn connect(
    h: HWND,
    env: &ICoreWebView2Environment,
    c: ICoreWebView2Controller,
    tx: Sender<Value>,
) -> windows::core::Result<()> {
    let web = c.CoreWebView2()?;
    restrict(env, &web, None)?;
    let mut token = 0;
    web.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(a) = args else { return Ok(()) };
            if text(|p| a.Source(p)) != HOME {
                return Ok(());
            }
            let Ok(v) = serde_json::from_str::<Value>(&text(|p| a.WebMessageAsJson(p))) else {
                return Ok(());
            };
            match v["op"].as_str().unwrap_or("") {
                "viewReply" | "viewFocus" | "viewEditor" | "viewClose" => preview::command(&v),
                "files" => {
                    let list = a
                        .cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?
                        .AdditionalObjects()?;
                    let mut count = 0;
                    list.Count(&mut count)?;
                    let mut paths = Vec::new();
                    for i in 0..count.min(16) {
                        let file = list.GetValueAtIndex(i)?.cast::<ICoreWebView2File>()?;
                        let path = text(|p| file.Path(p));
                        if !path.is_empty() {
                            paths.push(path);
                        }
                    }
                    post(json!({"event":"files","paths":paths}));
                }
                "capture" => {
                    let ticket = v["ticket"].as_u64().unwrap_or_default();
                    capture(ticket, v["document"].clone()).unwrap_or_else(|_| {
                        post(json!({"event":"captured","data":"","ticket":ticket,"document":v["document"]}))
                    })
                }
                "height" => resize(
                    h,
                    v["width"].as_i64().unwrap_or(460) as i32,
                    v["height"].as_i64().unwrap_or(74) as i32,
                ),
                "drag" => {
                    PostMessageW(h, DRAG, 0, 0);
                }
                "minimize" => {
                    ShowWindow(h, SW_MINIMIZE);
                }
                "tray" => {
                    if tray(h, NIM_ADD) {
                        ShowWindow(h, SW_HIDE);
                    } else {
                        ShowWindow(h, SW_MINIMIZE);
                    }
                }
                "close" => {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
                "record" | "finish" | "cancel" | "cancelProbe" | "probe" | "removeModel"
                | "forget" | "init" | "vault" | "chooseDraft" | "observed" | "page" | "detachPage" | "submit"
                | "stop" | "save" | "permissions" | "rememberListing" | "resume"
                | "rebuildSettings" | "dictation" => {
                    tx.send(v).unwrap_or_else(|_| {
                        post(json!({"event":"error","text":"桌面服务已经停止，请检查安装目录。"}))
                    });
                }
                _ => {}
            }
            Ok(())
        })),
        &mut token,
    )?;
    // The top-level window may already be 460 x 74. In that case resize()
    // won't emit WM_SIZE, leaving the controller's initial desktop-sized bounds.
    let mut client = RECT::default();
    GetClientRect(h, &mut client);
    c.SetBounds(Bounds {
        left: 0,
        top: 0,
        right: client.right,
        bottom: client.bottom,
    })?;
    c.SetIsVisible(true)?;
    VIEW.set(Some(c.clone()));
    resize(h, 460, 74);
    c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
    web.Navigate(&HSTRING::from(HOME))
}

unsafe fn create(h: HWND, tx: Sender<Value>) -> windows::core::Result<()> {
    let folder = bridge::home().join("webview");
    let options: ICoreWebView2EnvironmentOptions =
        webview2_com::CoreWebView2EnvironmentOptions::default().into();
    CreateCoreWebView2EnvironmentWithOptions(
        PCWSTR::null(),
        &HSTRING::from(folder.as_path()),
        &options,
        &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |err, env| {
            let Some(env) = env else {
                fatal(h, format!("{err:?}"));
                return Ok(());
            };
            let e = env.clone();
            let tx = tx.clone();
            let result = env.CreateCoreWebView2Controller(
                Handle(h),
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |err, c| {
                    if let Some(c) = c {
                        if let Err(e) = connect(h, &e, c, tx.clone()) {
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
            Ok(())
        })),
    )
}

pub fn run() {
    unsafe {
        if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return;
        }
        let module = GetModuleHandleW(null());
        let class = w!("xloom.studio.desktop");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: module,
            hIcon: LoadIconW(module, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: GetSysColorBrush(COLOR_WINDOW),
            lpszClassName: class,
            ..Default::default()
        });
        let dpi = GetDpiForSystem().max(96) as i32;
        let (width, height) = (460 * dpi / 96, 74 * dpi / 96);
        let h = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            w!("X"),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if h.is_null() {
            fatal(h, std::io::Error::last_os_error());
            return;
        }
        WINDOW.store(h as usize, Ordering::Release);
        let (tx, join) = bridge::start();
        resize(h, 460, 74);
        ShowWindow(h, if hidden() { SW_SHOWNOACTIVATE } else { SW_SHOW });
        if let Err(err) = create(h, tx.clone()) {
            fatal(h, err);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = tx.send(json!({"op":"shutdown"}));
        drop(tx);
        CoUninitialize();
        let _ = join.join();
    }
}
