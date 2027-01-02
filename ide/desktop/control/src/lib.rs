//! Local xhost control transport. The trusted embedding process selects the
//! installation, command-line grants and images. Do not forward untrusted
//! packets or let a web page supply arguments to this API.
pub mod revision;

use serde_json::{json, Value};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
fn why(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Handshake {
    errors: Receiver<String>,
    deadline: Instant,
    active: bool,
}

/// One child, owned by a single caller. Async calls use numeric IDs supplied
/// by the caller. Private requests use strings to keep the two disjoint.
pub struct Client {
    opening: Option<Handshake>,
    query_id: u64,
    child: Child,
    output: Receiver<Value>,
    pending: VecDeque<Value>,
}

impl Client {
    pub fn start(bin: &Path, args: &[String]) -> Result<Self> {
        let mut host = Self::launch(bin, args)?;
        while !host.ready(true)? {}
        Ok(host)
    }

    pub fn launch(bin: &Path, args: &[String]) -> Result<Self> {
        if !bin.is_absolute() {
            return Err(x_ide_text::t!("宿主目录必须是绝对路径").into());
        }
        let mut cmd = Command::new(bin.join(if cfg!(windows) { "xhost.exe" } else { "xhost" }));
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut child = cmd
            .arg("--control")
            .args(args)
            .current_dir(bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(why)?;
        let out = child.stdout.take().unwrap();
        let errors = child.stderr.take().unwrap();
        let (tx, output) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(out)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(packet) = serde_json::from_str(&line) {
                    if tx.send(packet).is_err() {
                        break;
                    }
                }
            }
        });
        let (diagnostic, stderr) = mpsc::channel();
        thread::spawn(move || {
            let last = BufReader::new(errors)
                .lines()
                .map_while(std::result::Result::ok)
                .last()
                .unwrap_or_default();
            let _ = diagnostic.send(last);
        });
        Ok(Self {
            opening: Some(Handshake {
                errors: stderr,
                deadline: Instant::now() + Duration::from_secs(14),
                active: false,
            }),
            query_id: 0,
            child,
            output,
            pending: VecDeque::new(),
        })
    }

    /// Consume one event at a time. Progress events never extend the deadline.
    /// Nonblocking callers can cancel activation by dropping the client.
    pub fn ready(&mut self, wait: bool) -> Result<bool> {
        let Some(handshake) = self.opening.as_mut() else {
            return Ok(true);
        };
        let remaining = handshake.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(x_ide_text::t!("宿主启动超时").into());
        }
        let limit = if wait { remaining } else { Duration::ZERO };
        let event = match self.output.recv_timeout(limit) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) if !wait => return Ok(false),
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(x_ide_text::t!("宿主启动超时").into()),
            Err(_) => {
                // Do not join a stderr reader if a broken child only closed stdout.
                let last = handshake
                    .errors
                    .recv_timeout(Duration::from_millis(100))
                    .unwrap_or_default();
                return Err(x_ide_text::t!("宿主没有启动。{1}", last));
            }
        };
        match event["event"].as_str() {
            Some("active") => handshake.active = true,
            Some("fault") => return Err(event["reason"].as_str().unwrap_or(x_ide_text::t!("织入失败")).into()),
            Some("ready") if handshake.active => {
                self.opening = None;
                return Ok(true);
            }
            Some("ready") => return Err(x_ide_text::t!("线未激活，请检查依赖和应用数据。").into()),
            _ => {}
        }
        Ok(false)
    }

    fn send(&mut self, op: Value) -> Result<()> {
        if self.opening.is_some() {
            return Err(x_ide_text::t!("宿主尚未就绪").into());
        }
        let pipe = self.child.stdin.as_mut().ok_or(x_ide_text::t!("宿主已关闭"))?;
        // Avoid a pipe write for each quoted fragment in a large control packet.
        let mut packet = serde_json::to_vec(&op).map_err(why)?;
        packet.push(b'\n');
        pipe.write_all(&packet).map_err(why)
    }

    /// Submit an asynchronous request. Collect its reply with try_recv.
    /// Callers must not reuse an ID while a previous request is in flight.
    pub fn call(
        &mut self,
        id: u32,
        strand: &str,
        tool: &str,
        args: Value,
        timeout: u32,
    ) -> Result<()> {
        self.send(
            json!({"id":id,"op":"call","strand":strand,"tool":tool,"args":args,"limit_ms":timeout}),
        )
    }

    pub fn replace(&mut self, id: u32, file: &Path) -> Result<()> {
        let file = file.to_str().ok_or(x_ide_text::t!("镜像路径无法转换为文本"))?;
        self.send(json!({"op":"replace","id":id,"images":[file]}))
    }

    pub fn try_recv(&mut self) -> std::result::Result<Value, mpsc::TryRecvError> {
        if let Some(value) = self.pending.pop_front() {
            return Ok(value);
        }
        loop {
            let packet = self.output.try_recv()?;
            if !packet["id"].is_string() {
                return Ok(packet);
            }
            // A reply to a timed-out private operation is never a new event.
        }
    }

    pub fn query(&mut self, strand: &str, tool: &str, args: Value) -> Result<Value> {
        self.request(json!({"op":"call","strand":strand,"tool":tool,"args":args,"limit_ms":5000}))
    }

    pub fn tools(&mut self) -> Result<Value> {
        self.request(json!({"op":"tools"}))
    }

    pub fn save(&mut self) -> Result<()> {
        if self.request(json!({"op":"save"}))?.is_null() {
            Ok(())
        } else {
            Err(x_ide_text::t!("保存结果未确认").into())
        }
    }

    fn request(&mut self, mut packet: Value) -> Result<Value> {
        self.query_id = self.query_id.checked_add(1).ok_or(x_ide_text::t!("调用序号已用尽"))?;
        let id = format!("sync-{}", self.query_id);
        packet["id"] = json!(id);
        self.send(packet)?;
        let until = Instant::now() + Duration::from_secs(6);
        loop {
            let left = until
                .checked_duration_since(Instant::now())
                .ok_or(x_ide_text::t!("等待宿主回复超时"))?;
            let mut r = self.output.recv_timeout(left).map_err(why)?;
            if r["id"] == id {
                if let Some(e) = r["error"].as_str() {
                    return Err(e.into());
                }
                if r.get("error").is_some() {
                    return Err(x_ide_text::t!("宿主回复无效。").into());
                }
                return r
                    .get_mut("ok")
                    .map(Value::take)
                    .ok_or_else(|| x_ide_text::t!("宿主没有返回结果。").into());
            }
            // A progress call or another asynchronous operation can finish
            // during the request. Keep its reply, never replay an older query.
            if !r["id"].is_string() {
                self.pending.push_back(r);
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        if self.opening.is_some() {
            // No control request has been issued to this child yet.
            let _ = self.child.kill();
        }
        let end = Instant::now() + Duration::from_secs(6);
        while let Ok(None) = self.child.try_wait() {
            if Instant::now() >= end {
                let _ = self.child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.wait();
    }
}
