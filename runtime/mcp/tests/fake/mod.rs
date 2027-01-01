//! 假的 MCP 服务，只给测试用。两代协议都会，标准输入输出和 HTTP 共用同一套工具。

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::Duration,
};

use serde_json::{json, Value};

pub const NEW: &str = "2026-07-28";

/// 假服务的状态。
#[derive(Default)]
pub struct Brain {
    pub new: bool,
    pub grown: Mutex<bool>,
    pub cancelled: Mutex<Vec<Value>>,
    /// 客户端对我们提问的回答。
    pub answers: Mutex<HashMap<String, Value>>,
    pub answered: Condvar,
}

fn error(code: i64, message: &str) -> Value {
    json!({"error": {"code": code, "message": message}})
}

impl Brain {
    /// 回答一条消息。`send` 用来在回答以前先发别的。通知没有回答。
    pub fn reply(&self, m: &Value, send: &dyn Fn(Value)) -> Option<Value> {
        let method = m["method"].as_str().unwrap_or("");
        let p = &m["params"];
        let Some(id) = m.get("id") else {
            if method == "notifications/cancelled" {
                self.cancelled.lock().unwrap().push(p["requestId"].clone());
            }
            return None;
        };
        if method.is_empty() {
            let key = id.as_str().unwrap_or("").to_string();
            self.answers.lock().unwrap().insert(key, m.clone());
            self.answered.notify_all();
            return None;
        }
        let modern = p["_meta"]["io.modelcontextprotocol/protocolVersion"] == NEW;
        let mut out = match method {
            "initialize" if !self.new => json!({"result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {"listChanged": true}},
                "serverInfo": {"name": "fake", "version": "1"}
            }}),
            "server/discover" if self.new && modern => json!({"result": {
                "supportedVersions": [NEW], "capabilities": {"tools": {"listChanged": true}}
            }}),
            _ if self.new != modern => error(-32601, "Method not found"),
            "tools/list" => json!({"result": self.page(p["cursor"].as_str())}),
            "tools/call" => self.call(p["name"].as_str().unwrap_or(""), &p["arguments"], send),
            _ => error(-32601, "Method not found"),
        };
        out["jsonrpc"] = "2.0".into();
        out["id"] = id.clone();
        Some(out)
    }

    fn page(&self, cursor: Option<&str>) -> Value {
        let tool = |name: &str| json!({"name": name, "description": format!("工具 {name}"), "inputSchema": {"type": "object"}});
        if cursor.is_none() {
            let echo = json!({"name": "echo", "description": "原样返回", "inputSchema": {
                "type": "object", "properties": {"text": {"type": "string", "x-mcp-header": "Text"}}
            }});
            return json!({"tools": [echo, tool("picture"), tool("fail")], "nextCursor": "二"});
        }
        assert_eq!(cursor, Some("二"));
        let mut all = vec![
            tool("sleep"),
            tool("grow"),
            tool("ask"),
            tool("env"),
            tool("cancelled"),
            tool("die"),
        ];
        if *self.grown.lock().unwrap() {
            all.push(tool("grown"));
        }
        json!({"tools": all})
    }

    fn call(&self, name: &str, args: &Value, send: &dyn Fn(Value)) -> Value {
        let text = |t: String| json!({"result": {"content": [{"type": "text", "text": t}]}});
        match name {
            "echo" => text(args["text"].as_str().unwrap_or("没有").into()),
            "picture" => {
                json!({"result": {"content": [{"type": "image", "data": "iVBORw==", "mimeType": "image/png"}]}})
            }
            "fail" => {
                json!({"result": {"isError": true, "content": [{"type": "text", "text": "磁盘满了"}]}})
            }
            "sleep" => {
                thread::sleep(Duration::from_millis(args["ms"].as_u64().unwrap()));
                text(args["ms"].to_string())
            }
            "grow" => {
                *self.grown.lock().unwrap() = true;
                send(json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
                text("长大了".into())
            }
            "ask" => {
                send(json!({"jsonrpc": "2.0", "id": "p", "method": "ping"}));
                send(json!({"jsonrpc": "2.0", "id": "r", "method": "roots/list"}));
                let got = self.answers.lock().unwrap();
                let wait = Duration::from_secs(5);
                let (got, _) = self
                    .answered
                    .wait_timeout_while(got, wait, |g| g.len() < 2)
                    .unwrap();
                text(format!(
                    "{} {}",
                    got["p"]["result"], got["r"]["error"]["code"]
                ))
            }
            "env" => text(
                std::env::vars()
                    .map(|(k, v)| format!("{k}={v}\n"))
                    .collect(),
            ),
            "cancelled" => text(json!(*self.cancelled.lock().unwrap()).to_string()),
            "die" => {
                eprintln!("配置文件坏了");
                std::process::exit(3)
            }
            _ => error(-32602, "Unknown tool"),
        }
    }
}

/// 用标准输入输出服务，一直到输入关上。
pub fn stdio(kind: &str) {
    let brain = Arc::new(Brain {
        new: kind == "new",
        ..Default::default()
    });
    if kind == "silent" {
        eprintln!("正在下载 12%");
        thread::sleep(Duration::from_secs(60));
    }
    if kind == "stubborn" {
        // 再启动一个程序，两个都不理会输入关上。连到测试的端口上，断开就说明被结束了。
        let port = std::env::var("FAKE_PORT").unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(ARGS)
            .env("FAKE_MCP", "child")
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let _here = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        talk(&brain);
        thread::sleep(Duration::from_secs(60));
        let _ = child.wait();
    }
    if kind == "child" {
        let port = std::env::var("FAKE_PORT").unwrap();
        let _here = TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        thread::sleep(Duration::from_secs(60));
    }
    talk(&brain);
    if let Ok(file) = std::env::var("FAKE_BYE") {
        std::fs::write(file, "再见").unwrap();
    }
}

/// 再启动一次测试程序，让它当服务。
pub const ARGS: [&str; 3] = ["fake_server", "--exact", "--nocapture"];

fn talk(brain: &Arc<Brain>) {
    let say = |m: Value| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "{m}").unwrap();
        out.flush().unwrap();
    };
    println!("提示：这一行不是 JSON");
    let mut all = Vec::new();
    for line in std::io::stdin().lines() {
        let m: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if m["params"]["name"] == "stall" {
            // 不再读输入。
            thread::sleep(Duration::from_secs(60));
        }
        if m["method"] == "subscriptions/listen" {
            continue;
        }
        let brain = brain.clone();
        // 每条一个线程，慢的不挡快的，回答的先后和提问的不同。
        all.push(thread::spawn(move || {
            if let Some(answer) = brain.reply(&m, &say) {
                say(answer);
            }
        }));
    }
    for one in all {
        let _ = one.join();
    }
}

/// HTTP 的假服务收到的一个请求。
#[derive(Clone, Debug)]
pub struct Got {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

pub struct Http {
    pub port: u16,
    pub brain: Brain,
    pub got: Mutex<Vec<Got>>,
    /// 现在的会话。换一个，旧的就过期了。
    pub session: AtomicUsize,
    /// 正在听通知的连接。
    pub ears: Mutex<Vec<TcpStream>>,
}

pub fn read_request(from: &mut impl BufRead) -> Option<Got> {
    let mut line = String::new();
    from.read_line(&mut line).ok()?;
    let mut first = line.split_whitespace();
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        from.read_line(&mut line).ok()?;
        let Some((k, v)) = line.trim_end().split_once(": ") else {
            break;
        };
        assert!(
            headers.insert(k.to_lowercase(), v.to_string()).is_none(),
            "{k} was sent twice"
        );
    }
    let mut body = vec![
        0;
        headers
            .get("content-length")
            .map_or(0, |n| n.parse().unwrap())
    ];
    from.read_exact(&mut body).ok()?;
    Some(Got {
        method,
        path,
        headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    })
}

fn chunk(to: &mut impl Write, text: &str) {
    let _ = write!(to, "{:x}\r\n{text}\r\n", text.len());
    let _ = to.flush();
}

impl Http {
    pub fn start(new: bool) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let http = Arc::new(Self {
            port: listener.local_addr().unwrap().port(),
            brain: Brain {
                new,
                ..Default::default()
            },
            got: Mutex::default(),
            session: AtomicUsize::new(1),
            ears: Mutex::default(),
        });
        let keep = http.clone();
        thread::spawn(move || {
            for tcp in listener.incoming().flatten() {
                let http = keep.clone();
                thread::spawn(move || http.serve(tcp));
            }
        });
        http
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    pub fn count(&self, what: impl Fn(&Got) -> bool) -> usize {
        self.got.lock().unwrap().iter().filter(|g| what(g)).count()
    }

    fn serve(&self, mut tcp: TcpStream) {
        let Some(got) = read_request(&mut BufReader::new(tcp.try_clone().unwrap())) else {
            return;
        };
        self.got.lock().unwrap().push(got.clone());
        let mut plain = |status: &str, more: &str, body: &str| {
            let _ = write!(
                tcp,
                "HTTP/1.1 {status}\r\n{more}Content-Length: {}\r\n\r\n{body}",
                body.len()
            );
        };
        let path = got.path.split('?').next().unwrap();
        match path {
            "/moved" => return plain("307 Temporary Redirect", "Location: /mcp\r\n", ""),
            "/away" => {
                return plain(
                    "308 Permanent Redirect",
                    "Location: https://other.example.com/mcp?key=1\r\n",
                    "",
                )
            }
            "/login" => return plain("401 Unauthorized", "Content-Type: text/plain\r\n", "no key"),
            "/page" => {
                return plain(
                    "404 Not Found",
                    "Content-Type: text/html\r\n",
                    "<h1>404</h1>",
                )
            }
            "/web" => return plain("200 OK", "Content-Type: text/html\r\n", "<h1>你好</h1>"),
            "/slow" => {
                let _ = write!(tcp, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n");
                // 一点一点地发，每次读都有内容，但是总也发不完。
                while tcp.write_all(b" ").is_ok() {
                    thread::sleep(Duration::from_millis(50));
                }
                return;
            }
            "/cut" => {
                let _ = write!(tcp, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{{");
                return;
            }
            _ => {}
        }
        let h = |name: &str| got.headers.get(name).map(String::as_str);
        let method = got.body["method"].as_str().unwrap_or("");
        let session = format!("s{}", self.session.load(Ordering::SeqCst));
        if self.brain.new {
            if got.method != "POST" {
                return plain("405 Method Not Allowed", "", "");
            }
            let name = got.body["params"]["name"].as_str();
            let text = got.body["params"]["arguments"]["text"].as_str();
            let good = h("mcp-protocol-version") == Some(NEW)
                && h("mcp-method") == Some(method)
                && (method != "tools/call" || h("mcp-name") == name)
                && (name != Some("echo") || h("mcp-param-text") == Some(&encoded(text.unwrap())));
            if !good {
                let body = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32020, "message": "HeaderMismatch"}});
                return plain(
                    "400 Bad Request",
                    "Content-Type: application/json\r\n",
                    &body.to_string(),
                );
            }
        } else if method != "initialize" {
            if h("mcp-session-id") != Some(&session) {
                return plain("404 Not Found", "", "");
            }
            assert_eq!(h("mcp-protocol-version"), Some("2025-06-18"));
        }
        if got.method == "DELETE" {
            return plain("200 OK", "", "");
        }
        let stream = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n";
        if got.method == "GET" && h("last-event-id").is_some_and(|id| id.starts_with("later-")) {
            // 接着上次断开的地方，给出结果。
            let id: u64 = h("last-event-id").unwrap()[6..].parse().unwrap();
            let answer = json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "接上了"}]}});
            let _ = write!(tcp, "{stream}");
            chunk(&mut tcp, &format!("data: {answer}\n\n"));
            return chunk(&mut tcp, "");
        }
        if got.method == "GET" || method == "subscriptions/listen" {
            let _ = write!(tcp, "{stream}");
            chunk(&mut tcp, ": 开头\n\n");
            self.ears.lock().unwrap().push(tcp);
            return;
        }
        let name = got.body["params"]["name"].as_str().unwrap_or("");
        if name == "later" {
            let _ = write!(tcp, "{stream}");
            chunk(
                &mut tcp,
                &format!("id: later-{}\nretry: 50\ndata:\n\n", got.body["id"]),
            );
            return chunk(&mut tcp, "");
        }
        if ["ask", "grow", "sleep"].contains(&name) {
            // 用事件流回答，先发的消息走同一条流；变化的通知走长连接。
            let _ = write!(tcp, "{stream}");
            let out = Mutex::new(tcp);
            let say = |m: Value| {
                let text = format!("event: message\r\ndata: {m}\r\n\r\n");
                if m["method"] == "notifications/tools/list_changed" {
                    self.ears
                        .lock()
                        .unwrap()
                        .iter_mut()
                        .for_each(|ear| chunk(ear, &text));
                } else {
                    // 分成两块，断在一个字的中间也没关系。
                    let out = &mut *out.lock().unwrap();
                    let _ = write!(out, "{:x}\r\n", text.len());
                    for part in text.as_bytes().chunks(7) {
                        let _ = out.write_all(part);
                        let _ = out.flush();
                    }
                    let _ = out.write_all(b"\r\n");
                }
            };
            let answer = self.brain.reply(&got.body, &say).unwrap();
            say(answer);
            return chunk(&mut *out.lock().unwrap(), "");
        }
        match self.brain.reply(&got.body, &|_| {}) {
            None => plain("202 Accepted", "", ""),
            Some(answer) => {
                let more =
                    format!("Content-Type: application/json\r\nMCP-Session-Id: {session}\r\n");
                let more = if method == "initialize" {
                    more.as_str()
                } else {
                    "Content-Type: application/json\r\n"
                };
                plain("200 OK", more, &answer.to_string());
            }
        }
    }
}

fn encoded(text: &str) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if text.is_ascii() {
        text.into()
    } else {
        format!("=?base64?{}?=", STANDARD.encode(text))
    }
}
