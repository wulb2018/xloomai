//! Local shells have distinct immutable top-level assets and message receivers.
//! The child document can request only the resources of its own current view.
use std::ptr::null_mut;
use webview2_com::{
    take_pwstr, DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::{
    core::{Interface, HSTRING, PWSTR},
    Win32::{Foundation::RECT as Bounds, UI::Shell::SHCreateMemStream},
};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

/// # Safety
/// The window and WebView controller must be live on this STA.
pub unsafe fn fit(h: HWND, c: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let mut r = RECT::default();
    GetClientRect(h, &mut r);
    c.SetBounds(Bounds {
        left: 0,
        top: 0,
        right: r.right,
        bottom: r.bottom,
    })
}

/// # Safety
/// Forward the actual arguments of this window's Win32 procedure.
pub unsafe fn window_event(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    controller: impl FnOnce() -> Option<ICoreWebView2Controller>,
) -> bool {
    match msg {
        WM_SIZE if w != SIZE_MINIMIZED as usize => {
            if let Some(c) = controller() {
                let _ = fit(h, &c);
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
        _ => return false,
    }
    true
}

unsafe fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut p = PWSTR::null();
    if read(&mut p).is_ok() {
        take_pwstr(p)
    } else {
        String::new()
    }
}

/// # Safety
/// Called only on the trusted shell's WebView message callback on this STA.
pub unsafe fn file_paths(
    a: &ICoreWebView2WebMessageReceivedEventArgs,
    limit: u32,
) -> windows::core::Result<Vec<String>> {
    let list = a
        .cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?
        .AdditionalObjects()?;
    let mut count = 0;
    list.Count(&mut count)?;
    let mut paths = Vec::new();
    for i in 0..count.min(limit) {
        let file = list.GetValueAtIndex(i)?.cast::<ICoreWebView2File>()?;
        let path = text(|p| file.Path(p));
        if !path.is_empty() {
            paths.push(path);
        }
    }
    Ok(paths)
}

unsafe fn respond(
    env: &ICoreWebView2Environment,
    a: &ICoreWebView2WebResourceRequestedEventArgs,
    data: &[u8],
    headers: &str,
) -> windows::core::Result<()> {
    let (status, label) = if data.is_empty() {
        (404, "Not Found")
    } else {
        (200, "OK")
    };
    a.SetResponse(&env.CreateWebResourceResponse(
        SHCreateMemStream(Some(data)).as_ref(),
        status,
        &HSTRING::from(label),
        &HSTRING::from(headers),
    )?)
}

fn frame_asset(path: &str, frame: &str, page: &impl Fn(&str) -> String) -> (&'static str, String) {
    let name = if path.is_empty() { "index.html" } else { path };
    if name == "__bridge.js" {
        return ("text/javascript", frame.to_owned());
    }
    let body = page(name);
    match name.rsplit('.').next().unwrap_or("") {
        "html" => (
            "text/html",
            format!(
                "<!doctype html><meta charset=utf-8><script src=\"/__bridge.js\"></script>{}",
                open_errors(&body)
            ),
        ),
        "js" => ("text/javascript", body),
        "css" => ("text/css", body),
        "svg" => ("image/svg+xml", body),
        "json" => ("application/json", body),
        _ => ("text/plain", String::new()),
    }
}

/// The page has no origin of its own, so its own scripts count as foreign and
/// their errors arrive as a bare "Script error.". Asking for them openly makes
/// the browser report the message, file and line to the page itself.
fn open_errors(html: &str) -> String {
    const TAG: &str = "<script";
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() + 64);
    let mut done = 0;
    for (at, _) in lower.match_indices(TAG) {
        let end = at + TAG.len();
        if lower[end..].starts_with(|c: char| c.is_ascii_whitespace()) {
            out.push_str(&html[done..end]);
            out.push_str(" crossorigin");
            done = end;
        }
    }
    out.push_str(&html[done..]);
    out
}

type Asset = (&'static str, &'static str, &'static [u8]);
pub struct Site {
    pub origin: &'static str,
    pub files: &'static [Asset],
    pub frame: &'static str,
}

impl Site {
    /// # Safety
    /// Bind exactly once before navigation, with a trusted HTTPS origin distinct
    /// from the sandboxed frame. Both COM objects must belong to this STA.
    pub unsafe fn bind(
        &self,
        env: &ICoreWebView2Environment,
        web: &ICoreWebView2,
        page: impl Fn(&str) -> String + 'static,
        message: impl Fn(&ICoreWebView2WebMessageReceivedEventArgs, String) -> windows::core::Result<()>
            + 'static,
    ) -> windows::core::Result<()> {
        let site = self.origin;
        let files = self.files;
        let frame = self.frame;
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
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(a) = args else { return Ok(()) };
                let uri = text(|p| a.Request()?.Uri(p));
                if let Some(path) = uri.strip_prefix("https://page.x/") {
                    let (mime, data) = frame_asset(path, frame, &page);
                    let headers = format!("Content-Type: {mime}; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nAccess-Control-Allow-Origin: *\r\nContent-Security-Policy: default-src 'none'; img-src https://page.x data:; style-src https://page.x 'unsafe-inline'; script-src https://page.x; base-uri 'none'; form-action 'none'; frame-ancestors {site}; sandbox allow-scripts");
                    return respond(&env, &a, data.as_bytes(), &headers);
                }
                let (mime, data) = uri.strip_prefix(site)
                    .and_then(|path| files.iter().find(|(name, _, _)| *name == path))
                    .map(|(_, mime, data)| (*mime, *data))
                    .unwrap_or(("text/plain", &[]));
                let headers = format!("Content-Type: {mime}; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; img-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-src https://page.x; base-uri 'none'; form-action 'none'; frame-ancestors 'none'");
                respond(&env, &a, data, &headers)
            })),
            &mut token,
        )?;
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
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(a) = args else { return Ok(()) };
                if text(|p| a.Source(p)) != site {
                    return Ok(());
                }
                message(&a, text(|p| a.WebMessageAsJson(p)))
            })),
            &mut token,
        )?;
        Ok(())
    }
}
