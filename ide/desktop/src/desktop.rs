//! Windows-only adapter. WebView2 stays on the STA. Worker threads only enqueue data.
pub(crate) mod instance;
mod preview;
mod stage;
mod tray;
use crate::{bridge, handoff, place};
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
    CapturePreviewCompletedHandler, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, Microsoft::Web::WebView2::Win32::*,
};
use windows::{
    core::{Interface, HSTRING, PCWSTR},
    Win32::{
        Foundation::HWND as Handle,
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
        UI::{HiDpi::*, Input::KeyboardAndMouse::ReleaseCapture, WindowsAndMessaging::*},
    },
};
use x_window_host::{fit, window_event, Plan, Site};

const HOME: &str = "https://studio.x/";
const DELIVER: u32 = WM_APP + 1;
const DRAG: u32 = WM_APP + 3;
const SUMMON: u32 = WM_APP + 4;
/// Marks a close that comes from this program or its next version, not from the
/// user. Nothing is asked then. Older versions read it as an ordinary close.
const REPLACED: WPARAM = 1;
pub fn hidden() -> bool {
    std::env::var_os("X_STUDIO_HIDDEN").is_some() && std::env::var_os("X_STUDIO_HOME").is_some()
}
static BOOT_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn boot_ready() -> bool {
    BOOT_READY.load(Ordering::Acquire)
}

static WINDOW: AtomicUsize = AtomicUsize::new(0);
enum Delivery {
    Message(Value),
    Stage(Value),
    Plan(Plan, Value),
}
static EVENTS: Mutex<Vec<Delivery>> = Mutex::new(Vec::new());
thread_local! {
    static PAGES: RefCell<Value> = const {RefCell::new(Value::Null)};
    static BOOT_BROWSER: RefCell<Option<BootBrowser>> = const {RefCell::new(None)};
    static VIEW: RefCell<Option<ICoreWebView2Controller>> = const {RefCell::new(None)};
}

// The hidden installer probe owns a fresh profile. Closing its controller can
// return while WebView2 still holds the cache open. Keep the STA pumping until
// the browser for this environment has exited, before dropping the profile.
struct BootBrowser {
    env: ICoreWebView2Environment5,
    token: i64,
    exited: std::rc::Rc<std::cell::Cell<bool>>,
}

impl BootBrowser {
    unsafe fn watch(env: &ICoreWebView2Environment) -> windows::core::Result<Self> {
        let env = env.cast::<ICoreWebView2Environment5>()?;
        let exited = std::rc::Rc::new(std::cell::Cell::new(false));
        let flag = exited.clone();
        let mut token = 0;
        env.add_BrowserProcessExited(
            &webview2_com::BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
                flag.set(true);
                Ok(())
            })),
            &mut token,
        )?;
        Ok(Self { env, token, exited })
    }

    unsafe fn finish(self) {
        use std::time::{Duration, Instant};
        let end = Instant::now() + Duration::from_secs(9);
        let mut msg = MSG::default();
        while !self.exited.get() {
            let ms = end.saturating_duration_since(Instant::now()).as_millis() as u32;
            if ms == 0 {
                break;
            }
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else if !self.exited.get()
                && MsgWaitForMultipleObjectsEx(0, null(), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
                    != WAIT_OBJECT_0
            {
                break;
            }
        }
        let _ = self.env.remove_BrowserProcessExited(self.token);
    }
}

pub fn post(event: Value) {
    enqueue(Delivery::Message(event));
}

// Only the embedded X controller can supply the native plan. Neither the
// application's JSON events nor a browser message can install bindings.
pub fn install(plan: Plan, menu: Value) {
    enqueue(Delivery::Plan(plan, menu));
}

/// To the delivered program's own window. The IDE itself has none.
pub fn show(event: Value) {
    enqueue(Delivery::Stage(event));
}

/// The window that ends the program when it closes.
fn root() -> HWND {
    stage::window().unwrap_or(WINDOW.load(Ordering::Acquire) as HWND)
}

// Leave through the same path as the user's own close, so everything is saved.
pub fn leave() {
    unsafe {
        PostMessageW(root(), WM_CLOSE, REPLACED, 0);
    }
}

fn enqueue(event: Delivery) {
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
    if x_bundle::checking_boot() {
        PostMessageW(h, WM_CLOSE, 0, 0);
        return;
    }
    let h = stage::window().unwrap_or(h);
    let text = x_ide_text::t!("无法启动 X 桌面窗口。请检查 WebView2。\n{1}", reason);
    handoff::report(Err(&text));
    MessageBoxW(h, instance::wide(&text).as_ptr(), w!("X"), MB_ICONERROR);
    PostMessageW(h, WM_CLOSE, REPLACED, 0);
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
    let (x, y) = stage::beside(width, height).unwrap_or((x, y));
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
        _ if window_event(h, msg, w, l, controller) => {
            if msg == WM_DPICHANGED {
                post(json!({"event":"dpi"}));
            }
        }
        WM_DESTROY => {
            preview::dismiss();
            tray::remove(h);
            if let Some(c) = VIEW.take() {
                let _ = c.Close();
            }
            if stage::window().is_none() {
                PostQuitMessage(0);
            }
        }
        _ if tray::handle(h, msg, w, l) => {}
        SUMMON => {
            // Another start of this program found it already open.
            tray::command(h, "trayClick");
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            if !hidden() {
                SetForegroundWindow(h);
            }
        }
        DRAG => {
            stage::moved();
            ReleaseCapture();
            SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
        }
        DELIVER => {
            if let Some(c) = controller() {
                let events = std::mem::take(&mut *EVENTS.lock().unwrap());
                if let Ok(web) = c.CoreWebView2() {
                    for event in events {
                        if x_bundle::checking_boot() {
                            // Only a native Plan event confirms a live page, a valid
                            // session and a reply from the X window controller.
                            match event {
                                Delivery::Plan(_, _) => {
                                    BOOT_READY.store(true, Ordering::Release);
                                    PostMessageW(h, WM_CLOSE, 0, 0);
                                    break;
                                }
                                Delivery::Message(v) if v["event"] == "error" => {
                                    PostMessageW(h, WM_CLOSE, 0, 0);
                                    break;
                                }
                                _ => continue,
                            }
                        }
                        let mut e = match event {
                            Delivery::Message(e) => e,
                            Delivery::Stage(e) => {
                                stage::receive(e);
                                continue;
                            }
                            Delivery::Plan(plan, menu) => tray::install(plan, menu),
                        };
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

const SITE_ROOT: Site = Site {
    origin: HOME,
    files: &[
        (
            "channel.js",
            "text/javascript",
            include_bytes!("../ui/channel.js"),
        ),
        ("", "text/html", include_bytes!("../ui/index.html")),
        ("main.css", "text/css", include_bytes!("../ui/main.css")),
        (
            "dictation.js",
            "text/javascript",
            include_bytes!("../../controller/dictation.js"),
        ),
        (
            "main.js",
            "text/javascript",
            include_bytes!("../ui/main.js"),
        ),
        (
            "settings.js",
            "text/javascript",
            include_bytes!("../ui/settings.js"),
        ),
        ("mark.svg", "image/svg+xml", include_bytes!("../mark.svg")),
        (
            "motion.svg",
            "image/svg+xml",
            include_bytes!("../motion.svg"),
        ),
    ],
    frame: include_str!("../ui/frame.js"),
};

const SITE_EN: Site = Site {
    origin: HOME,
    files: &[
        (
            "channel.js",
            "text/javascript",
            include_bytes!("../ui/en/channel.js"),
        ),
        ("", "text/html", include_bytes!("../ui/en/index.html")),
        ("main.css", "text/css", include_bytes!("../ui/en/main.css")),
        (
            "dictation.js",
            "text/javascript",
            include_bytes!("../ui/en/dictation.js"),
        ),
        (
            "main.js",
            "text/javascript",
            include_bytes!("../ui/en/main.js"),
        ),
        (
            "settings.js",
            "text/javascript",
            include_bytes!("../ui/en/settings.js"),
        ),
        ("mark.svg", "image/svg+xml", include_bytes!("../mark.svg")),
        (
            "motion.svg",
            "image/svg+xml",
            include_bytes!("../motion.svg"),
        ),
    ],
    frame: include_str!("../ui/en/frame.js"),
};

fn root_site(english: bool) -> &'static Site {
    if english { &SITE_EN } else { &SITE_ROOT }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_page_selection() {
        let home = tempfile::tempdir().unwrap();
        let site = |name: &str| {
            std::fs::write(home.path().join("language.json"), json!({"language": name}).to_string()).unwrap();
            let use_en = crate::language::test_start(home.path());
            let site = root_site(use_en);
            let data = site.files.iter().find(|item| item.0.is_empty()).unwrap().2;
            std::str::from_utf8(data).unwrap()
        };
        assert!(site("zh").contains("lang=\"zh-CN\""));
        assert!(site("en").contains(if crate::language::ENGLISH { "lang=\"en\"" } else { "lang=\"zh-CN\"" }));
        assert!(site("en").contains("id=\"languageRow\" hidden"));
    }
}

unsafe fn connect(
    h: HWND,
    env: &ICoreWebView2Environment,
    c: ICoreWebView2Controller,
    tx: Sender<Value>,
) -> windows::core::Result<()> {
    let web = c.CoreWebView2()?;
    let site = root_site(crate::language::english());
    site.bind(env, &web,
        |name|PAGES.with_borrow(|assets| assets[name].as_str().unwrap_or("").to_owned()),
        move |a, raw| {
            let Ok(v) = serde_json::from_str::<Value>(&raw) else { return Ok(()) };
            match v["op"].as_str().unwrap_or("") {
                "viewReply" | "viewFocus" | "viewEditor" | "viewClose" => preview::command(&v),
                "raise" => stage::raise(),
                "tuck" => stage::tuck(),
                "working" => stage::working(v["on"] == true),
                "saveLanguage" => post(crate::language::message(Some(&v["language"]))),
                "files" => {
                    let paths = x_window_host::file_paths(a, 16)?;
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
                name @ ("minimize" | "tray" | "close") => tray::command(h, name),
                "record" | "finish" | "cancel" | "cancelProbe" | "probe" | "removeModel"
                | "forget" | "init" | "vault" | "chooseDraft" | "observed" | "page" | "pageError" | "detachPage" | "submit"
                | "stop" | "save" | "permissions" | "rememberListing" | "resume"
                | "rebuildSettings" | "dictation" => {
                    let request = if v["op"] == "init" {
                        post(crate::language::message(None));
                        json!({"op":"init", "tray":tray::available()})
                    } else {
                        v
                    };
                    tx.send(request).unwrap_or_else(|_| {
                        post(json!({"event":"error","text":x_ide_text::t!("桌面服务已经停止，请检查安装目录。")}))
                    });
                }
                _ => {}
            }
            Ok(())
        },
    )?;
    // An unchanged initial size may not generate WM_SIZE.
    fit(h, &c)?;
    c.SetIsVisible(true)?;
    VIEW.set(Some(c.clone()));
    resize(h, 460, 74);
    if stage::window().is_none() {
        c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
    }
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
            if x_bundle::checking_boot() {
                // Older runtimes may lack this notification. The explicit
                // profile close in boot_check still gates the ready code.
                BOOT_BROWSER.set(BootBrowser::watch(&env).ok());
            }
            stage::create(&env, tx.clone());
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

// A delivered program opens once per desk. The IDE keeps its own session lock.
fn enter(taken_over: bool) -> bool {
    let place = place::here();
    let Some(app) = &place.app else {
        return true;
    };
    let _ = std::fs::create_dir_all(&place.desk);
    let Some(key) = instance::key(&place.desk, app) else {
        return true;
    };
    match instance::claim(&key, taken_over) {
        instance::Claim::Mine => {
            // The window that replaced it may still need the previous file.
            if !taken_over {
                handoff::clean(place);
            }
            true
        }
        instance::Claim::AlreadyOpen => false,
        instance::Claim::StillOpen if taken_over => {
            handoff::report(Err(
                x_ide_text::t!("同名的旧软件还开着，30 秒内没有退出。请先关掉它再交付。"),
            ));
            false
        }
        instance::Claim::StillOpen => {
            // SAFETY: both texts are terminated and no window owns the message.
            unsafe {
                MessageBoxW(
                    null_mut(),
                    instance::wide(x_ide_text::t!("这个软件上次关闭后还没有完全退出，30 秒内没有等到。请稍后再打开。")).as_ptr(),
                    w!("X"),
                    MB_ICONWARNING,
                );
            }
            false
        }
    }
}

pub fn run() {
    let taken_over =
        std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(handoff::TAKE_OVER));
    if taken_over {
        handoff::await_report();
    }
    unsafe {
        if let Err(reason) = bridge::check_locations() {
            if x_bundle::checking_boot() {
                return;
            }
            let text = x_ide_text::t!("无法启动 X 桌面窗口。\n{1}", reason);
            handoff::report(Err(&text));
            MessageBoxW(
                null_mut(),
                instance::wide(&text).as_ptr(),
                w!("X"),
                MB_ICONERROR,
            );
            return;
        }
        if !enter(taken_over) {
            return;
        }
        if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return;
        }
        let module = GetModuleHandleW(null());
        // A delivered program shows its own window. This one then only comes
        // up beside it when the user, or something that matters, asks for it.
        let mut class = instance::wide(&instance::class(place::here()));
        let mut owner = null_mut();
        if let Some(release) = place::release() {
            owner = stage::open(&class, &release["look"]);
            if owner.is_null() {
                fatal(owner, std::io::Error::last_os_error());
                return;
            }
            class = instance::wide("xloom.studio.palette");
        }
        let class = class.as_ptr();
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
            if owner.is_null() { WS_EX_APPWINDOW } else { 0 },
            class,
            w!("X"),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            owner,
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
        if !x_bundle::checking_boot() && owner.is_null() {
            ShowWindow(h, if hidden() { SW_SHOWNOACTIVATE } else { SW_SHOW });
        }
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
        if let Some(browser) = BOOT_BROWSER.take() {
            browser.finish();
        }
        CoUninitialize();
        let _ = join.join();
    }
}
