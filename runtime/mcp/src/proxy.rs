//! 看系统设了什么代理。只读，不改任何设置。
//!
//! 先看环境变量，没有再看 Windows 的系统代理。不是本机的网址都用 https，所以只关心 https 的代理。

use base64::{engine::general_purpose::STANDARD, Engine};

#[derive(Debug, PartialEq)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    /// `Proxy-Authorization` 的内容。
    pub login: Option<String>,
}

/// 系统的设置。
#[derive(Clone, Default)]
pub struct Setup {
    pub proxy: Option<String>,
    /// 这些地址不走代理。
    pub skip: Vec<String>,
}

impl Setup {
    pub fn system() -> Self {
        let env = |name: &str| {
            [name.to_string(), name.to_lowercase()]
                .iter()
                .find_map(|n| std::env::var(n).ok())
                .filter(|v| !v.trim().is_empty())
        };
        let mut setup = Self {
            proxy: env("HTTPS_PROXY").or_else(|| env("ALL_PROXY")),
            skip: env("NO_PROXY")
                .iter()
                .flat_map(|v| v.split(','))
                .map(|s| s.trim().into())
                .collect(),
        };
        if setup.proxy.is_none() {
            if let Some((proxy, skip)) = windows() {
                setup.proxy = Some(proxy);
                setup.skip.extend(skip);
            }
        }
        setup
    }

    /// 连这个地址要不要走代理，走哪一个。
    pub fn route(&self, host: &str) -> Result<Option<Proxy>, String> {
        let Some(proxy) = &self.proxy else {
            return Ok(None);
        };
        if self.skip.iter().any(|rule| skips(rule, host)) {
            return Ok(None);
        }
        let full = if proxy.contains("://") {
            proxy.clone()
        } else {
            format!("http://{proxy}")
        };
        let bad = || "cannot read the proxy address set in the system".to_string();
        let url = url::Url::parse(&full).map_err(|_| bad())?;
        if url.scheme() != "http" {
            return Err(format!(
                "the system proxy uses {}; only http proxies are supported",
                url.scheme()
            ));
        }
        let login = (!url.username().is_empty()).then(|| {
            let text = [
                decode(url.username()),
                b":".to_vec(),
                decode(url.password().unwrap_or("")),
            ]
            .concat();
            format!("Basic {}", STANDARD.encode(text))
        });
        Ok(Some(Proxy {
            host: url
                .host_str()
                .ok_or_else(bad)?
                .trim_matches(['[', ']'])
                .into(),
            port: url.port_or_known_default().ok_or_else(bad)?,
            login,
        }))
    }
}

/// 换回网址里写成 `%40` 这样的字符。
fn decode(text: &str) -> Vec<u8> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| text.get(i + 1..i + 3)).flatten();
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(n) => {
                out.push(n);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    out
}

/// `example.com`、`.example.com`、`*.example.com`、`10.*`、`<local>`、`*`。
fn skips(rule: &str, host: &str) -> bool {
    let (rule, host) = (rule.trim().to_ascii_lowercase(), host.to_ascii_lowercase());
    if rule.is_empty() {
        return false;
    }
    if rule == "<local>" {
        return !host.contains(['.', ':']);
    }
    if rule.contains('*') {
        return glob(rule.as_bytes(), host.as_bytes());
    }
    let name = rule.trim_start_matches('.');
    host == name
        || host
            .strip_suffix(name)
            .is_some_and(|front| front.ends_with('.'))
}

fn glob(rule: &[u8], text: &[u8]) -> bool {
    match rule.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|n| glob(rest, &text[n..])),
        Some((c, rest)) => text.first() == Some(c) && glob(rest, &text[1..]),
    }
}

#[cfg(windows)]
fn windows() -> Option<(String, Vec<String>)> {
    use windows_sys::Win32::System::Registry::*;
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn get(name: &str, kind: u32, buf: &mut [u16]) -> Option<usize> {
        let folder = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
        let mut size = size_of_val(buf) as u32;
        // SAFETY: 名字以 0 结尾，size 是 buf 的字节数。
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                folder.as_ptr(),
                wide(name).as_ptr(),
                kind,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        (code == 0).then_some(size as usize / 2)
    }
    let text = |name| {
        let mut buf = vec![0u16; 8192];
        let n = get(name, RRF_RT_REG_SZ, &mut buf)?;
        Some(
            String::from_utf16_lossy(&buf[..n])
                .trim_end_matches('\0')
                .to_string(),
        )
    };
    let mut on = [0u16; 2];
    get("ProxyEnable", RRF_RT_REG_DWORD, &mut on)?;
    if on == [0, 0] {
        return None;
    }
    let skip = text("ProxyOverride").unwrap_or_default();
    Some((
        pick(&text("ProxyServer")?)?,
        skip.split(';').map(|s| s.trim().into()).collect(),
    ))
}

#[cfg(not(windows))]
fn windows() -> Option<(String, Vec<String>)> {
    None
}

/// Windows 的写法：`主机:端口`，或者 `http=主机:端口;https=主机:端口;socks=主机:端口`。
#[cfg_attr(not(windows), allow(dead_code))]
fn pick(server: &str) -> Option<String> {
    if !server.contains('=') {
        return Some(server.trim().into()).filter(|s: &String| !s.is_empty());
    }
    let of = |kind: &str| {
        server
            .split(';')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| k.trim() == kind)
            .map(|(_, v)| v.trim())
    };
    of("https")
        .map(Into::into)
        .or_else(|| Some(format!("socks://{}", of("socks")?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_proxy_is_followed() {
        let setup = |proxy: &str, skip: &[&str]| Setup {
            proxy: Some(proxy.into()),
            skip: skip.iter().map(|s| s.to_string()).collect(),
        };
        let plain = Proxy {
            host: "127.0.0.1".into(),
            port: 7897,
            login: None,
        };
        assert_eq!(Setup::default().route("a.com"), Ok(None));
        assert_eq!(setup("127.0.0.1:7897", &[]).route("a.com"), Ok(Some(plain)));
        let named = setup("http://me%40x:p%3Aw@proxy.lan:80", &[])
            .route("a.com")
            .unwrap()
            .unwrap();
        assert_eq!((named.host.as_str(), named.port), ("proxy.lan", 80));
        assert_eq!(
            named.login,
            Some(format!("Basic {}", STANDARD.encode("me@x:p:w")))
        );
        assert!(setup("socks5://127.0.0.1:1", &[])
            .route("a.com")
            .unwrap_err()
            .contains("socks5"));
        for (rule, host, skipped) in [
            ("a.com", "a.com", true),
            ("a.com", "b.a.com", true),
            ("a.com", "ba.com", false),
            (".a.com", "b.a.com", true),
            ("*.a.com", "b.A.com", true),
            ("*.a.com", "a.com", false),
            ("10.*", "10.0.0.1", true),
            ("<local>", "printer", true),
            ("<local>", "a.com", false),
            ("*", "a.com", true),
            ("", "a.com", false),
        ] {
            let got = setup("h:1", &[rule]).route(host).unwrap();
            assert_eq!(got.is_none(), skipped, "{rule} {host}");
        }
    }

    #[test]
    fn the_windows_way_of_writing() {
        assert_eq!(pick("127.0.0.1:7897"), Some("127.0.0.1:7897".into()));
        assert_eq!(pick("http=a:1;https=b:2"), Some("b:2".into()));
        assert_eq!(pick("socks=c:3"), Some("socks://c:3".into()));
        assert_eq!(pick("http=a:1"), None);
        assert_eq!(pick(""), None);
    }
}
