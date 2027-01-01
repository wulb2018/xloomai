//! 由宿主保管的 key（net.md 3.1）。请求头里的占位符到发送时才换成内容，回答里原样出现的换成星号。
use super::*;
use header::HeaderValue;
use hyper::body::Bytes;
use x_keys::{Keys, Secret};
use x_xir::check_key_name;

/// 占位符是 `\u{1}名字\u{1}`。HTTP 不允许头部里有这个字符，所以不会和正常的内容混淆。
const MARK: char = '\u{1}';

#[derive(Default)]
pub(in crate::runtime) struct Policy {
    store: Option<Arc<Keys>>,
    /// 线的全名和 key 的名字。
    grants: Vec<(String, String)>,
}

/// 一次请求能用的 key。
pub(super) struct Access<'a> {
    store: Option<Arc<Keys>>,
    declared: &'a [String],
    granted: Vec<String>,
}

/// 要发送的头部，和其中填进去的 key。
pub(super) struct Filled {
    pub headers: Vec<(String, HeaderValue)>,
    pub secrets: Vec<Secret>,
}

impl Runtime {
    /// 放行：全名是 `strand` 的线可以用名叫 `key` 的 key，镜像自己也要声明。默认不放行，可以多次调用。
    pub fn allow_key(&mut self, strand: &str, key: &str) -> Result<(), String> {
        if strand.is_empty() {
            return Err("a key grant needs the full name of the strand".into());
        }
        check_key_name(key).map_err(|e| format!("invalid key name: {e}"))?;
        if self.clock.is_virtual() {
            return Err("offline: the test runtime cannot use keys".into());
        }
        self.st().keys.grants.push((strand.into(), key.into()));
        Ok(())
    }
    /// 从哪一组里读 key，默认是 `x_keys::DEFAULT`。
    pub fn use_keys(&mut self, keys: Keys) {
        self.st().keys.store = Some(Arc::new(keys));
    }
}

impl Policy {
    pub(super) fn access<'a>(&self, strand: &str, declared: &'a [String]) -> Access<'a> {
        let mine = self.grants.iter().filter(|(s, _)| s == strand);
        Access {
            store: self.store.clone(),
            declared,
            granted: mine.map(|(_, key)| key.clone()).collect(),
        }
    }
}

impl Access<'_> {
    /// 换掉占位符。`host` 是地址里主机的原文，和联网授权用的是同一份。
    pub(super) async fn fill(
        &self,
        list: Headers,
        url: &Url,
        host: &str,
        permit: &Arc<Permit>,
    ) -> Result<Filled, Failure> {
        let bad = |_| Failure::Bad("invalid HTTP request".into());
        let mut filled = Filled {
            headers: vec![],
            secrets: vec![],
        };
        for (name, value) in list {
            if !valid_header(&name) {
                continue;
            }
            let value = match split(&value)? {
                None => HeaderValue::from_str(&value).map_err(bad)?,
                Some((before, key, after)) => {
                    permit.check()?;
                    let read = self.read(key, url, host, permit.clone()).await;
                    permit.check()?;
                    let secret = read.map_err(|reason| Failure::Key {
                        name: key.into(),
                        reason,
                    })?;
                    let text = Secret::new([before, secret.expose(), after].concat());
                    let mut value = HeaderValue::from_str(text.expose()).map_err(bad)?;
                    value.set_sensitive(true);
                    filled.secrets.push(secret);
                    value
                }
            };
            filled.headers.push((name, value));
        }
        Ok(filled)
    }
    /// 错误时返回原因，只给宿主看。每次现读，换了 key 马上生效。
    async fn read(
        &self,
        key: &str,
        url: &Url,
        host: &str,
        permit: Arc<Permit>,
    ) -> Result<Secret, String> {
        let has = |list: &[String]| list.iter().any(|k| k == key);
        if !has(self.declared) {
            return Err("the image did not declare it; add `allow key` in `x.pack`".into());
        }
        if !has(&self.granted) {
            return Err("the host did not allow it".into());
        }
        if url.scheme() != "https" {
            return Err("it can only be sent over https".into());
        }
        // 别的程序正在存 key 时要等它，所以不占用线的线程。
        let (store, name) = (self.store.clone(), key.to_owned());
        let found = io().spawn_blocking(move || {
            if permit.revoked() {
                return Err("network access was revoked".to_owned());
            }
            match store {
                Some(keys) => keys.get(&name),
                None => Keys::open(x_keys::DEFAULT)?.get(&name),
            }
        });
        let found = found.await.map_err(|e| e.to_string())??;
        let (secret, to) = found.ok_or("it is not stored yet")?;
        if !allowed(std::slice::from_ref(&to), url, host) {
            return Err(format!("it can only be sent to {to}"));
        }
        Ok(secret)
    }
}

/// 占位符前面的文字、名字、后面的文字。没有占位符时为空。
fn split(value: &str) -> Result<Option<(&str, &str, &str)>, Failure> {
    let mut parts = value.split(MARK);
    let before = parts.next().unwrap_or_default();
    match (parts.next(), parts.next(), parts.next()) {
        (None, ..) => Ok(None),
        (Some(key), Some(after), None) if check_key_name(key).is_ok() => {
            Ok(Some((before, key, after)))
        }
        _ => Err(Failure::Bad(
            "invalid key in a request header; use `with_key` or `with_bearer`".into(),
        )),
    }
}

/// 遮住回答和错误里原样出现的 key。长度不变，`content-length` 仍然对得上。
pub(super) fn mask(res: &mut Result<Response, Failure>, secrets: &[Secret]) {
    for secret in secrets {
        let key = secret.expose();
        let hide = |text: &mut String| {
            if text.contains(key) {
                *text = text.replace(key, &"*".repeat(key.len()));
            }
        };
        match res {
            Ok(r) => {
                r.headers.iter_mut().for_each(|(_, value)| hide(value));
                hide_bytes(&mut r.body, key.as_bytes());
            }
            Err(Failure::Denied(text) | Failure::Bad(text)) => hide(text),
            Err(_) => {}
        }
    }
}

pub(super) fn hide_bytes(body: &mut [u8], key: &[u8]) {
    let mut at = 0;
    while let Some(i) = body[at..].iter().position(|b| *b == key[0]) {
        at += i;
        if body[at..].starts_with(key) {
            body[at..at + key.len()].fill(b'*');
            at += key.len();
        } else {
            at += 1;
        }
    }
}

/// 遮住一段一段来的内容里的 key。末尾像是 key 的开头时先留着，和下一段一起看。
pub(super) struct Veil {
    secrets: Vec<Secret>,
    kept: Vec<u8>,
}
impl Veil {
    pub(super) fn new(secrets: Vec<Secret>) -> Self {
        let kept = vec![];
        Self { secrets, kept }
    }
    pub(super) fn pass(&mut self, part: Bytes) -> Bytes {
        if self.secrets.is_empty() {
            return part;
        }
        let mut data = std::mem::take(&mut self.kept);
        data.extend_from_slice(&part);
        let mut at = 0;
        while at < data.len() {
            let rest = &data[at..];
            let keys = || self.secrets.iter().map(|s| s.expose().as_bytes());
            // 可能是更长的一个，还要看后面。
            if keys().any(|k| k.len() > rest.len() && k.starts_with(rest)) {
                self.kept = data.split_off(at);
                break;
            }
            let whole = keys().filter(|k| rest.starts_with(k)).map(<[u8]>::len);
            match whole.max().unwrap_or(0) {
                0 => at += 1,
                n => {
                    data[at..at + n].fill(b'*');
                    at += n
                }
            }
        }
        data.into()
    }
    /// 后面没有了，把留着的给出来。
    pub(super) fn rest(&mut self) -> Bytes {
        let mut data = std::mem::take(&mut self.kept);
        for secret in &self.secrets {
            hide_bytes(&mut data, secret.expose().as_bytes())
        }
        data.into()
    }
}
