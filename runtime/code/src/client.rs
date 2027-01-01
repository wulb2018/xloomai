//! 启动 `x lsp`，和它说话。

use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{channel, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use crate::Files;

/// 一次提问最多等这么久。
const LIMIT: Duration = Duration::from_secs(30);

/// 为什么没有得到回答。
pub enum Fault {
    /// 它退出了，重新启动就好。
    Gone,
    /// 等了太久，或者它说不行。再试也一样。
    No(String),
}

impl From<Fault> for String {
    fn from(f: Fault) -> Self {
        match f {
            Fault::Gone => "the X language server exited unexpectedly".into(),
            Fault::No(why) => why,
        }
    }
}

pub struct Client {
    child: Child,
    stdin: ChildStdin,
    answers: Receiver<Value>,
    next: u64,
    /// 已经告诉它的内容。
    open: HashMap<PathBuf, String>,
}

impl Client {
    pub fn start(x: &Path) -> Result<Self, String> {
        let mut command = Command::new(x);
        command
            .args(["lsp", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => format!("X compiler not found: {}", x.display()),
            _ => format!("cannot start the X compiler {}: {e}", x.display()),
        })?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("cannot start the X language server".into());
        };
        let (give, answers) = channel();
        thread::spawn(move || {
            let mut from = BufReader::new(stdout);
            while let Ok(Some(message)) = receive(&mut from) {
                // 诊断之类的通知不用管。
                if message.get("id").is_some() && give.send(message).is_err() {
                    return;
                }
            }
        });
        let mut client = Self {
            child,
            stdin,
            answers,
            next: 0,
            open: HashMap::new(),
        };
        client.ask(
            "initialize",
            json!({"processId": null, "rootUri": null, "capabilities": {}}),
        )?;
        client.tell("initialized", json!({}))?;
        Ok(client)
    }

    /// 让它看到的和磁盘上的一样。
    pub fn sync(&mut self, files: &Files) -> Result<(), Fault> {
        let gone: Vec<_> = self
            .open
            .keys()
            .filter(|p| !files.contains_key(*p))
            .cloned()
            .collect();
        for path in gone {
            self.tell(
                "textDocument/didClose",
                json!({"textDocument": {"uri": to_uri(&path)}}),
            )?;
            self.open.remove(&path);
        }
        for (path, text) in files {
            let uri = to_uri(path);
            match self.open.get(path) {
                Some(old) if old == text => continue,
                Some(_) => self.tell(
                    "textDocument/didChange",
                    json!({"textDocument": {"uri": uri, "version": self.next}, "contentChanges": [{"text": text}]}),
                )?,
                None => self.tell(
                    "textDocument/didOpen",
                    json!({"textDocument": {"uri": uri, "languageId": "x", "version": self.next, "text": text}}),
                )?,
            }
            self.next += 1;
            self.open.insert(path.clone(), text.clone());
        }
        // `x.pack` 和项目外的依赖也可能变了，让它重新读。
        self.tell("workspace/didChangeWatchedFiles", json!({"changes": []}))
    }

    pub fn ask(&mut self, method: &str, params: Value) -> Result<Value, Fault> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let until = Instant::now() + LIMIT;
        loop {
            match self
                .answers
                .recv_timeout(until.saturating_duration_since(Instant::now()))
            {
                Ok(mut answer) if answer["id"] == id => {
                    return match answer["error"]["message"].as_str() {
                        Some(why) => Err(Fault::No(format!("the X language server said: {why}"))),
                        None => Ok(answer["result"].take()),
                    }
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(Fault::No(format!(
                        "no answer from the X language server in {} seconds",
                        LIMIT.as_secs()
                    )))
                }
                Err(RecvTimeoutError::Disconnected) => return Err(Fault::Gone),
            }
        }
    }

    fn tell(&mut self, method: &str, params: Value) -> Result<(), Fault> {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}))
    }

    fn send(&mut self, message: &Value) -> Result<(), Fault> {
        let text = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{text}", text.len())
            .and_then(|()| self.stdin.flush())
            .map_err(|_| Fault::Gone)
    }

    #[cfg(test)]
    pub fn crash(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn receive(from: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut size = 0;
    loop {
        let mut line = String::new();
        if from.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.strip_prefix("Content-Length:") {
            size = n.trim().parse().map_err(io::Error::other)?;
        }
    }
    let mut body = vec![0; size];
    from.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(io::Error::other)
}

pub fn to_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    let text = path.to_string_lossy();
    let text = if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    };
    match text.strip_prefix("//") {
        Some(share) if cfg!(windows) => return to_escaped(out, share),
        _ if !text.starts_with('/') => out.push('/'),
        _ => {}
    }
    to_escaped(out, &text)
}

fn to_escaped(mut out: String, text: &str) -> String {
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

pub fn from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == b'%' {
            let hex = std::str::from_utf8(rest.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(rest[i]);
            i += 1;
        }
    }
    let text = String::from_utf8(bytes).ok()?;
    if !cfg!(windows) {
        return Some(text.into());
    }
    let text = text.replace('/', "\\");
    // `\e:\a` → `E:\a`，别的是共享文件夹 `主机\a`。
    Some(match text.strip_prefix('\\') {
        Some(local) if local.as_bytes().get(1) == Some(&b':') => {
            PathBuf::from(local[..1].to_ascii_uppercase() + &local[1..])
        }
        _ => PathBuf::from(format!(r"\\{text}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_go_back_and_forth() {
        let all: &[&str] = if cfg!(windows) {
            &[r"E:\项目 a\b%.x", r"\\主机\共享\a.x"]
        } else {
            &["/项目 a/b%.x", "/a\\b.x"]
        };
        for path in all {
            assert_eq!(
                from_uri(&to_uri(Path::new(path))),
                Some(PathBuf::from(path)),
                "{path}"
            );
        }
        if cfg!(windows) {
            assert_eq!(from_uri("file:///e%3A/a.x"), Some(PathBuf::from(r"E:\a.x")));
        }
        assert_eq!(from_uri("http://a"), None);
        assert_eq!(from_uri("file:///%zz"), None);
    }
}
