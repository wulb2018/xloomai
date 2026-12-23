//! 网页控件（WebView2）：应用自己的窗口、试用时看不见的窗口、上网查资料的窗口、设置的窗口。
//!
//! 控件只能在界面线程里用。别的线程拿着 [`Pages`] 发请求，等它回答。

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap, VecDeque},
    path::PathBuf,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler,
    AddScriptToExecuteOnDocumentCreatedCompletedHandler,
    CallDevToolsProtocolMethodCompletedHandler, CapturePreviewCompletedHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    ExecuteScriptCompletedHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler,
};
use windows::{
    core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND as Hwnd, RECT as Rect},
        System::Com::{
            CoCreateInstance, IStream, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FileOpenDialog, IFileOpenDialog, SHCreateMemStream, FOS_FILEMUSTEXIST,
            FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
        },
    },
};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::HiDpi::*, UI::WindowsAndMessaging::*,
};

use super::{setup as own, wide};
pub use crate::screen::Which;
use crate::{
    screen::{Asked, Wanted, What},
    setup::{self, KeyAsk},
    site::Site,
};

/// 界面的文件：路径和内容。
pub type Files = BTreeMap<String, Vec<u8>>;
type Reply<T> = oneshot::Sender<Result<T, String>>;

/// 设置的网址和应用的不同，应用的界面碰不到设置里的东西。
fn host(which: Which) -> &'static str {
    match which {
        Which::Settings | Which::Key => "https://settings.x/",
        _ => "https://app.x/",
    }
}

/// 用户看得到、能打字的窗口。
fn seen(which: Which) -> bool {
    matches!(which, Which::App | Which::Settings | Which::Key)
}

/// 界面只能用自己的文件，不能连外面。要联网的事由 X 做，那里有用户同意过的名单。
const POLICY: &str = "default-src 'self' data: blob:; script-src 'self' 'unsafe-inline'; \
    style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-src 'none'; object-src 'none'; \
    form-action 'none'; base-uri 'self'";
const WM_ASK: u32 = WM_APP + 7;

enum Ask {
    Open(Which, Site, Reply<()>),
    Visit(String, Reply<()>),
    Script(Which, String, Reply<Value>),
    Shot(Which, Reply<Vec<u8>>),
    Shade(Which, Option<bool>, Reply<()>),
    Post(Which, Value),
    Close(Which),
    Confirm(String, Reply<bool>),
    Pick(Asked, Reply<Option<PathBuf>>),
    Key(KeyAsk, Reply<bool>),
    KeyStored,
}

#[derive(Clone)]
pub struct Pages {
    queue: Arc<Mutex<VecDeque<Ask>>>,
    window: Arc<AtomicUsize>,
    problems: Arc<Mutex<HashMap<Which, Vec<String>>>>,
}

const GONE: &str = "窗口已经关了";

impl Pages {
    fn send(&self, ask: Ask) {
        self.queue.lock().unwrap().push_back(ask);
        let window = self.window.load(Ordering::Acquire);
        if window != 0 {
            unsafe { PostMessageW(window as HWND, WM_ASK, 0, 0) };
        }
    }

    async fn ask<T>(&self, limit: u64, ask: impl FnOnce(Reply<T>) -> Ask) -> Result<T, String> {
        let (to, answer) = oneshot::channel();
        self.send(ask(to));
        match tokio::time::timeout(std::time::Duration::from_secs(limit), answer).await {
            Ok(done) => done.map_err(|_| GONE.to_string())?,
            Err(_) => Err(format!("界面 {limit} 秒没有反应")),
        }
    }

    /// 打开界面，已经开着的换成新的文件重新加载。页面加载完才返回。
    pub async fn open(&self, which: Which, site: Site) -> Result<(), String> {
        self.problems.lock().unwrap().remove(&which);
        self.ask(40, |to| Ask::Open(which, site, to)).await
    }

    /// 打开网上的一页。
    pub async fn visit(&self, url: &str) -> Result<(), String> {
        self.ask(40, |to| Ask::Visit(url.into(), to)).await
    }

    /// 在页面里运行一段脚本，等它做完，返回 `return` 的值。
    pub async fn script(&self, which: Which, code: &str) -> Result<Value, String> {
        self.ask(60, |to| Ask::Script(which, code.into(), to)).await
    }

    /// 截图，PNG。
    pub async fn shot(&self, which: Which) -> Result<Vec<u8>, String> {
        self.ask(20, |to| Ask::Shot(which, to)).await
    }

    /// 让这个页面以为系统是深色或者浅色的，空着是照系统的来。只影响它自己。
    pub async fn shade(&self, which: Which, dark: Option<bool>) -> Result<(), String> {
        self.ask(20, |to| Ask::Shade(which, dark, to)).await
    }

    /// 给页面发一条消息。
    pub fn post(&self, which: Which, message: Value) {
        self.send(Ask::Post(which, message));
    }

    pub fn close(&self, which: Which) {
        self.send(Ask::Close(which));
    }

    /// 弹出一个对话框，要用户点头。
    pub async fn confirm(&self, text: &str) -> bool {
        self.ask(600, |to| Ask::Confirm(text.into(), to)).await.unwrap_or(false)
    }

    /// 请用户选一个文件夹或者程序。他没选就是 `None`。
    pub async fn pick(&self, what: Asked) -> Result<Option<PathBuf>, String> {
        self.ask(1800, |to| Ask::Pick(what, to)).await
    }

    /// 打开“填 key”的窗口，等用户填好。他关掉窗口就是假。
    pub async fn key(&self, ask: KeyAsk) -> Result<bool, String> {
        self.ask(24 * 3600, |to| Ask::Key(ask, to)).await
    }

    /// key 已经存好，关掉窗口。
    pub fn key_stored(&self) {
        self.send(Ask::KeyStored);
    }

    /// 上次看过以后，页面又报了哪些错误。
    pub fn problems(&self, which: Which) -> Vec<String> {
        self.problems.lock().unwrap().remove(&which).unwrap_or_default()
    }
}

struct View {
    window: HWND,
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
    files: Rc<RefCell<Arc<Files>>>,
    loading: Rc<RefCell<Option<Reply<()>>>>,
    scripts: Rc<RefCell<HashMap<u64, Reply<Value>>>>,
}

struct Desk {
    pages: Pages,
    calls: mpsc::UnboundedSender<Wanted>,
    /// 网页控件存缓存的目录。
    folder: PathBuf,
    app: HWND,
    environment: Option<ICoreWebView2Environment>,
    views: HashMap<Which, View>,
    /// 正在建的，建好以后接着打开。
    making: HashMap<Which, Vec<Ask>>,
    /// 正在请用户填的 key，填好了告诉谁。
    key: Option<(KeyAsk, Reply<bool>)>,
    next: u64,
}

thread_local! {
    static DESK: RefCell<Option<Desk>> = const { RefCell::new(None) };
}

fn desk<T>(f: impl FnOnce(&mut Desk) -> T) -> Option<T> {
    DESK.with(|d| d.borrow_mut().as_mut().map(f))
}

/// 在界面线程里准备好。`app` 是应用的窗口，没有时写空。界面要调用的工具从 `calls` 出去。
pub fn start(folder: PathBuf, app: HWND, calls: mpsc::UnboundedSender<Wanted>) -> Pages {
    let pages =
        Pages { queue: Arc::default(), window: Arc::default(), problems: Arc::default() };
    unsafe {
        let class = wide("xide.pages");
        let module = GetModuleHandleW(null());
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(asked),
            hInstance: module,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            module,
            null(),
        );
        pages.window.store(window as usize, Ordering::Release);
    }
    let desk = Desk {
        pages: pages.clone(),
        calls,
        folder,
        app,
        environment: None,
        views: HashMap::new(),
        making: HashMap::new(),
        key: None,
        next: 1,
    };
    DESK.with(|d| *d.borrow_mut() = Some(desk));
    pages
}

/// 只要看不见的窗口时用：自己开一个界面线程，进程结束才停。自动测试没有应用的窗口，用这个。
pub fn hidden(folder: PathBuf, calls: mpsc::UnboundedSender<Wanted>) -> Pages {
    let (to, made) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        com();
        let _ = to.send(start(folder, null_mut(), calls));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
    made.recv().expect("界面线程会先送出来")
}

/// 网页控件要求界面线程先这样准备。
pub unsafe fn com() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
}

/// 界面线程结束以前调用，关掉所有控件。
pub fn stop() {
    let desk = DESK.with(|d| d.borrow_mut().take());
    if let Some(desk) = desk {
        desk.pages.window.store(0, Ordering::Release);
        for view in desk.views.into_values() {
            unsafe {
                let _ = view.controller.Close();
            }
        }
        desk.pages.queue.lock().unwrap().clear();
    }
}

/// 应用窗口变大变小以后，控件跟着变。
pub fn fit(which: Which, area: RECT) {
    let controller = desk(|d| d.views.get(&which).map(|v| v.controller.clone())).flatten();
    if let Some(controller) = controller {
        unsafe {
            let _ = controller.SetBounds(rect(area));
            let _ = controller.NotifyParentWindowPositionChanged();
        }
    }
}

pub fn focus(which: Which) {
    let controller = desk(|d| d.views.get(&which).map(|v| v.controller.clone())).flatten();
    if let Some(controller) = controller {
        unsafe {
            let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

/// 打开设置的窗口，已经开着就拿到前面来。
pub fn settings() {
    let open = desk(|d| d.views.get(&Which::Settings).map(|v| v.window)).flatten();
    match open {
        Some(window) => own::front(window),
        None => unsafe {
            let (to, _) = oneshot::channel();
            handle(Ask::Open(Which::Settings, setup::page(), to));
        },
    }
}

/// 设置或者“填 key”的窗口关了。
pub fn closed(which: Which) {
    let view = desk(|d| d.views.remove(&which)).flatten();
    if let Some(view) = view {
        unsafe {
            let _ = view.controller.Close();
        }
    }
    if which == Which::Key {
        if let Some((_, to)) = desk(|d| d.key.take()).flatten() {
            let _ = to.send(Ok(false));
        }
    }
}

fn rect(r: RECT) -> Rect {
    Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

unsafe extern "system" fn asked(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg != WM_ASK {
        return DefWindowProcW(window, msg, w, l);
    }
    // 一次取一个：处理的时候可能又进来别的消息。
    while let Some(Some(ask)) = desk(|d| d.pages.queue.lock().unwrap().pop_front()) {
        handle(ask);
    }
    0
}

fn failed(what: &str, e: windows::core::Error) -> String {
    format!("{what}：{}", e.message().trim())
}

unsafe fn handle(ask: Ask) {
    let which = match &ask {
        Ask::Open(which, ..) => Some(*which),
        Ask::Visit(..) => Some(Which::Web),
        _ => None,
    };
    if let Some(which) = which {
        let ready = desk(|d| d.views.contains_key(&which)).unwrap_or(false);
        if !ready {
            let first = desk(|d| {
                let list = d.making.entry(which).or_default();
                list.push(ask);
                list.len() == 1
            });
            if first == Some(true) {
                make(which);
            }
            return;
        }
    }
    let view = |which| {
        desk(|d| {
            d.views.get(&which).map(|v: &View| {
                (v.window, v.controller.clone(), v.web.clone(), v.loading.clone(), v.scripts.clone())
            })
        })
        .flatten()
    };
    match ask {
        Ask::Open(which, site, to) => {
            let Some((window, controller, web, loading, _)) = view(which) else { return };
            desk(|d| *d.views[&which].files.borrow_mut() = site.files.clone());
            if which == Which::Trial {
                resize(window, &controller, &site);
            }
            *loading.borrow_mut() = Some(to);
            if let Err(e) = web.Navigate(&HSTRING::from(format!("{}index.html", host(which)))) {
                done(&loading, Err(failed("打不开界面", e)));
            }
        }
        Ask::Visit(url, to) => {
            let Some((_, _, web, loading, _)) = view(Which::Web) else { return };
            *loading.borrow_mut() = Some(to);
            if let Err(e) = web.Navigate(&HSTRING::from(url)) {
                done(&loading, Err(failed("打不开这个网址", e)));
            }
        }
        Ask::Script(which, code, to) => {
            let Some((_, _, web, _, scripts)) = view(which) else {
                let _ = to.send(Err("界面还没有打开".into()));
                return;
            };
            if which == Which::Web {
                // 网上的页面不能给我们发消息，只取一个马上就有的值。
                let handler = ExecuteScriptCompletedHandler::create(Box::new(move |e, text| {
                    let value = e
                        .map_err(|e| failed("读不了网页", e))
                        .and_then(|()| serde_json::from_str(&text).map_err(|e| e.to_string()));
                    let _ = to.send(value);
                    Ok(())
                }));
                let _ = web.ExecuteScript(&HSTRING::from(code), &handler);
                return;
            }
            let n = desk(|d| {
                d.next += 1;
                d.next
            });
            let n = n.unwrap_or(0);
            scripts.borrow_mut().insert(n, to);
            // 写错的脚本连函数都建不起来，所以交给 AsyncFunction，出错也能收到。
            let code = format!(
                "(async()=>{{const F=(async()=>{{}}).constructor;return await new F({})()}})()\
                 .then(v=>chrome.webview.postMessage({{script:{n},ok:v===undefined?null:v}}),\
                 e=>chrome.webview.postMessage({{script:{n},error:String(e&&e.message||e)}}));0",
                json!(code)
            );
            let _ = web.ExecuteScript(
                &HSTRING::from(code),
                &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))),
            );
        }
        Ask::Shot(which, to) => {
            let Some((_, _, web, ..)) = view(which) else {
                let _ = to.send(Err("界面还没有打开".into()));
                return;
            };
            let Some(stream) = SHCreateMemStream(None) else {
                let _ = to.send(Err("内存不够，截不了图".into()));
                return;
            };
            let from = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |e| {
                let done = e.and_then(|()| read_all(&from)).map_err(|e| failed("截不了图", e));
                let _ = to.send(done);
                Ok(())
            }));
            let _ = web.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &handler);
        }
        Ask::Shade(which, dark, to) => {
            let Some((_, _, web, ..)) = view(which) else {
                let _ = to.send(Err("界面还没有打开".into()));
                return;
            };
            shade(&web, dark, move |e| {
                let _ = to.send(e.map_err(|e| failed("换不了深浅色", e)));
            });
        }
        Ask::Post(which, message) => {
            if let Some((_, _, web, ..)) = view(which) {
                let _ = web.PostWebMessageAsJson(&HSTRING::from(message.to_string()));
            }
        }
        Ask::Close(which) => {
            let view = desk(|d| d.views.remove(&which)).flatten();
            if let Some(view) = view {
                let _ = view.controller.Close();
                closed(which);
                if which != Which::App {
                    DestroyWindow(view.window);
                }
            }
        }
        Ask::Confirm(text, to) => {
            let owner = desk(|d| d.app).unwrap_or(null_mut());
            let flags = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND;
            let answer = MessageBoxW(owner, wide(&text).as_ptr(), wide("要你同意").as_ptr(), flags);
            let _ = to.send(Ok(answer == IDYES));
        }
        Ask::Pick(what, to) => {
            let _ = to.send(choose(desk(|d| d.app).unwrap_or(null_mut()), what));
        }
        Ask::Key(ask, to) => {
            let site = setup::key_page(&ask);
            // 上一个还没填的不等了。
            desk(|d| d.key = Some((ask, to)));
            let (to, _) = oneshot::channel();
            handle(Ask::Open(Which::Key, site, to));
        }
        Ask::KeyStored => {
            if let Some((_, to)) = desk(|d| d.key.take()).flatten() {
                let _ = to.send(Ok(true));
            }
            handle(Ask::Close(Which::Key));
        }
    }
}

/// 系统的选文件夹、选文件窗口。要给出去的是什么，写在标题和按钮上。
unsafe fn choose(owner: HWND, what: Asked) -> Result<Option<PathBuf>, String> {
    thread_local!(static OPEN: Cell<bool> = const { Cell::new(false) });
    if super::shell::hidden() {
        // 自动测试时没有人选，用准备好的。
        return Ok(std::env::var_os("XIDE_PICK").map(PathBuf::from));
    }
    // 窗口开着的时候界面还会发消息来。
    if OPEN.replace(true) {
        return Err("选择的窗口已经开着".into());
    }
    let (title, button) = match what {
        Asked::Change => ("选一个文件夹，这个软件能看、也能改里面的文件", "让它看和改"),
        Asked::See => ("选一个文件夹，这个软件只能看里面的文件", "让它看"),
        Asked::Program => ("选一个程序，这个软件能运行它，它有你自己的权限", "让它运行"),
    };
    let chosen = (|| {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST;
        if what == Asked::Program {
            let only = COMDLG_FILTERSPEC { pszName: w!("程序"), pszSpec: w!("*.exe") };
            dialog.SetFileTypes(&[only])?;
        } else {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        dialog.SetOkButtonLabel(&HSTRING::from(button))?;
        match dialog.Show(Some(Hwnd(owner))) {
            // 按了取消。
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            done => done?,
        }
        let path = take_pwstr(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?);
        Ok(Some(PathBuf::from(path)))
    })();
    OPEN.set(false);
    chosen.map_err(|e| failed("打不开选择的窗口", e))
}

/// 整个环境共用一份深浅色设置，改那一份会让用户正看着的窗口跟着闪，所以只在这个页面里假装。
unsafe fn shade(
    web: &ICoreWebView2,
    dark: Option<bool>,
    then: impl FnOnce(windows::core::Result<()>) + 'static,
) {
    let value = match dark.or_else(super::given_theme) {
        Some(true) => "dark",
        Some(false) => "light",
        None => "",
    };
    let what = json!({"features": [{"name": "prefers-color-scheme", "value": value}]});
    let _ = web.CallDevToolsProtocolMethod(
        &HSTRING::from("Emulation.setEmulatedMedia"),
        &HSTRING::from(what.to_string()),
        &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |e, _| {
            then(e);
            Ok(())
        })),
    );
}

fn done(loading: &RefCell<Option<Reply<()>>>, result: Result<(), String>) {
    let to = loading.borrow_mut().take();
    if let Some(to) = to {
        let _ = to.send(result);
    }
}

unsafe fn read_all(stream: &IStream) -> windows::core::Result<Vec<u8>> {
    let mut about = STATSTG::default();
    stream.Stat(&mut about, STATFLAG_NONAME)?;
    let mut data = vec![0u8; about.cbSize as usize];
    stream.Seek(0, STREAM_SEEK_SET, None)?;
    let mut at = 0;
    while at < data.len() {
        let mut got = 0;
        let rest = &mut data[at..];
        stream.Read(rest.as_mut_ptr().cast(), rest.len() as u32, Some(&mut got)).ok()?;
        if got == 0 {
            break;
        }
        at += got as usize;
    }
    data.truncate(at);
    Ok(data)
}

/// 屏幕外面的窗口。控件要在一个显示着的窗口里才会画，截图才有东西。
unsafe fn outside() -> HWND {
    let class = wide("xide.outside");
    let module = GetModuleHandleW(null());
    RegisterClassExW(&WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(DefWindowProcW),
        hInstance: module,
        lpszClassName: class.as_ptr(),
        ..Default::default()
    });
    let window = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class.as_ptr(),
        null(),
        WS_POPUP,
        -30_000,
        -30_000,
        1000,
        800,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    ShowWindow(window, SW_SHOWNOACTIVATE);
    window
}

unsafe fn resize(window: HWND, controller: &ICoreWebView2Controller, site: &Site) {
    let dpi = GetDpiForWindow(window).max(96) as i32;
    let (w, h) = (site.look.width * dpi / 96, site.look.height * dpi / 96);
    SetWindowPos(window, null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    let _ = controller.SetBounds(Rect { left: 0, top: 0, right: w, bottom: h });
}

/// 建一个控件。先要有环境，再有控件，都是过一会儿才好。
unsafe fn make(which: Which) {
    let environment = desk(|d| d.environment.clone()).flatten();
    if let Some(environment) = environment {
        return make_view(which, environment);
    }
    let Some(folder) = desk(|d| d.folder.clone()) else { return };
    let options = CoreWebView2EnvironmentOptions::default();
    // 不然系统发现窗口在屏幕外面，会让页面停下来不画。
    options.set_additional_browser_arguments(
        "--disable-features=CalculateNativeWinOcclusion,msSmartScreenProtection".into(),
    );
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |e, environment| {
            match (e, environment) {
                (Ok(()), Some(environment)) => {
                    desk(|d| d.environment = Some(environment.clone()));
                    make_view(which, environment);
                }
                (e, _) => give_up(which, e.err()),
            }
            Ok(())
        },
    ));
    let made = CreateCoreWebView2EnvironmentWithOptions(
        PCWSTR::null(),
        &HSTRING::from(folder.as_path()),
        &options,
        &handler,
    );
    if let Err(e) = made {
        give_up(which, Some(e));
    }
}

fn give_up(which: Which, e: Option<windows::core::Error>) {
    let why = e.map(|e| e.message().trim().to_string()).unwrap_or_default();
    let why = format!("打不开网页控件，电脑上可能没有装 WebView2：{why}");
    if which == Which::Key {
        if let Some((_, to)) = desk(|d| d.key.take()).flatten() {
            let _ = to.send(Err(why.clone()));
        }
    } else if which == Which::Settings {
        own::failed(&why);
    }
    for ask in desk(|d| d.making.remove(&which)).flatten().unwrap_or_default() {
        if let Ask::Open(_, _, to) | Ask::Visit(_, to) = ask {
            let _ = to.send(Err(why.clone()));
        }
    }
}

unsafe fn make_view(which: Which, environment: ICoreWebView2Environment) {
    let window = match which {
        Which::App => desk(|d| d.app).filter(|w| !w.is_null()).unwrap_or_else(|| outside()),
        Which::Settings | Which::Key => {
            let owner = desk(|d| d.app).unwrap_or(null_mut());
            own::create(which, owner).unwrap_or_else(|| outside())
        }
        _ => outside(),
    };
    let env = environment.clone();
    let handler =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |e, controller| {
            let made = match (e, controller) {
                (Ok(()), Some(controller)) => set_up(which, window, &env, controller),
                (e, _) => Err(e.err().unwrap_or_else(windows::core::Error::empty)),
            };
            match made {
                Ok(()) => {
                    for ask in desk(|d| d.making.remove(&which)).flatten().unwrap_or_default() {
                        handle(ask);
                    }
                }
                // 还没建好，用户就关掉了窗口。
                Err(_) if IsWindow(window) == 0 => {
                    desk(|d| d.making.remove(&which));
                }
                Err(e) => give_up(which, Some(e)),
            }
            Ok(())
        }));
    if let Err(e) = environment.CreateCoreWebView2Controller(Hwnd(window), &handler) {
        give_up(which, Some(e));
    }
}

unsafe fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut text = PWSTR::null();
    if read(&mut text).is_err() {
        return String::new();
    }
    take_pwstr(text)
}

unsafe fn set_up(
    which: Which,
    window: HWND,
    environment: &ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
) -> windows::core::Result<()> {
    let web = controller.CoreWebView2()?;
    let mut area = RECT::default();
    GetClientRect(window, &mut area);
    controller.SetBounds(rect(area))?;
    controller.SetIsVisible(true)?;
    let settings = web.Settings()?;
    settings.SetAreDevToolsEnabled(false)?;
    settings.SetIsStatusBarEnabled(false)?;
    // 填 key 时要能点右键粘贴。
    let ours = host(which) != host(Which::App);
    settings.SetAreDefaultContextMenusEnabled(ours)?;
    settings.SetIsZoomControlEnabled(which == Which::App)?;
    // 屏幕外面的窗口弹了对话框没人能按。
    settings.SetAreDefaultScriptDialogsEnabled(which == Which::App)?;
    if ours {
        // 填过的内容不让控件自己记下来。
        let more: ICoreWebView2Settings4 = settings.cast()?;
        more.SetIsPasswordAutosaveEnabled(false)?;
        more.SetIsGeneralAutofillEnabled(false)?;
        more.SetAreBrowserAcceleratorKeysEnabled(false)?;
    }
    settings.SetIsWebMessageEnabled(which != Which::Web)?;

    let files = Rc::new(RefCell::new(Arc::<Files>::default()));
    let loading = Rc::new(RefCell::new(None));
    let scripts = Rc::new(RefCell::new(HashMap::<u64, Reply<Value>>::new()));
    let mut token = 0;
    let mine = which != Which::Web;

    if mine && super::given_theme().is_some() {
        shade(&web, None, |_| ());
    }
    if mine {
        let mut first = include_str!("bridge.js").to_string();
        if which == Which::Trial {
            first.push_str(include_str!("trial.js"));
        }
        web.AddScriptToExecuteOnDocumentCreated(
            &HSTRING::from(first),
            &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))),
        )?;
        web.AddWebResourceRequestedFilter(
            &HSTRING::from(format!("{}*", host(which))),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )?;
        let (env, from) = (environment.clone(), files.clone());
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let url = text(|t| args.Request()?.Uri(t));
                let path = url.strip_prefix(host(which)).unwrap_or("").split(['?', '#']).next().unwrap_or("");
                let path = if path.is_empty() { "index.html" } else { path };
                let from = from.borrow().clone();
                let (data, code): (&[u8], i32) = match from.get(path) {
                    Some(data) => (data, 200),
                    None => (&[], 404),
                };
                let headers = format!(
                    "Content-Type: {}\r\nContent-Security-Policy: {POLICY}\r\n\
                     Cache-Control: no-store\r\nX-Content-Type-Options: nosniff",
                    mime(path)
                );
                let answer = env.CreateWebResourceResponse(
                    SHCreateMemStream(Some(data)).as_ref(),
                    code,
                    &HSTRING::from(if code == 200 { "OK" } else { "Not Found" }),
                    &HSTRING::from(headers),
                )?;
                args.SetResponse(&answer)
            })),
            &mut token,
        )?;
        let running = scripts.clone();
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                if text(|t| args.Source(t)).starts_with(host(which)) {
                    if let Ok(v) = serde_json::from_str(&text(|t| args.WebMessageAsJson(t))) {
                        heard(which, v, &running);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        // 界面不能自己跳到别处；用户点的网址用浏览器打开。
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let url = text(|t| args.Uri(t));
                if url.starts_with(host(which)) {
                    return Ok(());
                }
                args.SetCancel(true)?;
                let mut by_user = BOOL(0);
                args.IsUserInitiated(&mut by_user)?;
                if by_user.as_bool() && seen(which) {
                    super::open(&url);
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    web.add_NewWindowRequested(
        &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            args.SetHandled(true)?;
            let mut by_user = BOOL(0);
            args.IsUserInitiated(&mut by_user)?;
            if by_user.as_bool() && seen(which) {
                super::open(&text(|t| args.Uri(t)));
            }
            Ok(())
        })),
        &mut token,
    )?;
    let waiting = loading.clone();
    web.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut good = BOOL(0);
            args.IsSuccess(&mut good)?;
            let result = if good.as_bool() {
                Ok(())
            } else {
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                args.WebErrorStatus(&mut status)?;
                Err(format!("打不开（{}）", reason(status)))
            };
            done(&waiting, result);
            Ok(())
        })),
        &mut token,
    )?;
    web.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(|_, args| {
            args.map_or(Ok(()), |a| a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
        })),
        &mut token,
    )?;
    let browser: ICoreWebView2_4 = web.cast()?;
    browser.add_DownloadStarting(
        &DownloadStartingEventHandler::create(Box::new(|_, args| {
            args.map_or(Ok(()), |a| a.SetCancel(true))
        })),
        &mut token,
    )?;
    if which == Which::App {
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                let mut key = 0;
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && key == 0x71 {
                    args.SetHandled(true)?;
                    super::shell::toggle();
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    let view = View { window, controller, web, files, loading, scripts };
    desk(|d| d.views.insert(which, view));
    if which == Which::App {
        super::shell::arrange();
    } else if ours && !super::shell::hidden() {
        focus(which);
    }
    Ok(())
}

/// 页面发来的消息。
fn heard(which: Which, mut v: Value, scripts: &RefCell<HashMap<u64, Reply<Value>>>) {
    if let Some(n) = v["script"].as_u64() {
        let to = scripts.borrow_mut().remove(&n);
        if let Some(to) = to {
            let _ = to.send(match v["error"].as_str() {
                Some(why) => Err(why.to_string()),
                None => Ok(v["ok"].take()),
            });
        }
    } else if let Some(problem) = v["problem"].as_str() {
        desk(|d| {
            let mut all = d.pages.problems.lock().unwrap();
            let list = all.entry(which).or_default();
            if list.len() < 30 && !list.iter().any(|p| p == problem) {
                list.push(problem.to_string());
            }
        });
    } else if v["close"] == true && host(which) != host(Which::App) {
        // 在页面里按了“关闭”或者 Esc。
        desk(|d| d.pages.close(which));
    } else if which == Which::Key {
        let ask = desk(|d| d.key.as_ref().map(|k| k.0.clone())).flatten();
        if let Some(ask) = ask {
            let wanted = Wanted { from: which, id: v["id"].take(), what: What::Key(ask, v["args"].take()) };
            desk(|d| d.calls.send(wanted));
        }
    } else if let Some(what) = What::read(&mut v) {
        let wanted = Wanted { from: which, id: v["id"].take(), what };
        desk(|d| d.calls.send(wanted));
    } else if let (true, Some(pages)) = (v["id"].is_u64(), desk(|d| d.pages.clone())) {
        pages.post(which, json!({"id": v["id"], "error": "第一个参数要写名字，例如 x.call(\"add\")"}));
    }
}

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        _ => "text/plain; charset=utf-8",
    }
}

fn reason(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match status {
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "没有这个网址",
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "等了太久",
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
        | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "连不上",
        COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED => "被取消了，可能是要下载的文件",
        _ => "网站返回了错误",
    }
}
