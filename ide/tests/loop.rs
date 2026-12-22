//! 整条路走一遍：假的大模型服务，真的 `x`、`xhost`。
//! 要先在仓库根目录编译好 `x`、`xhost`、`xtest`，或者用 `XIDE_BIN` 指到别处。

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use xide::{
    agent::{serve, Talk},
    settings::{Kind, Service, Settings},
    ui::{Action, Command, Event, Mode},
};

/// 大模型的一轮：说什么，调用哪些工具。
type Turn = (&'static str, Vec<(&'static str, Value)>);

const PACK: &str = "pack todo @0.1.0\nlisten \"127.0.0.1:8793\" to Web.page\n";
const WEB: &str = r#"use std.net

/// 网页。
strand Web @1 {
    /// 网页服务。
    give page: net.Handler@1
    keep count: I64 = 0

    weave {
        provide page = self
    }

    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text("第一版 \{count}")
    }

    /// 加一，返回现在是几。
    tool add() -> I64 {
        set count = count + 1
        return count
    }
}
"#;

fn script() -> Vec<Turn> {
    vec![
        ("", vec![("open_app", json!({"name": "todo", "create": true}))]),
        (
            "先写文件",
            vec![
                ("write_file", json!({"path": "x.pack", "content": PACK})),
                ("write_file", json!({"path": "web.x", "content": WEB.replace("-> I64 {", "-> String {")})),
            ],
        ),
        ("", vec![("edit_file", json!({"path": "web.x", "old": "-> String {", "new": "-> I64 {"}))]),
        ("", vec![("test", json!({})), ("run", json!({}))]),
        ("", vec![("call_tool", json!({"strand": "todo.Web", "tool": "add", "args": {}}))]),
        ("", vec![("edit_file", json!({"path": "web.x", "old": "第一版", "new": "第二版"}))]),
        ("", vec![("run", json!({}))]),
        ("做好了，按“打开应用”就能用。", vec![]),
    ]
}

const MAIL_PACK: &str = "pack mail @0.1.0\nallow net \"mail.example.com:443\"\n";
const MAIL: &str = r#"use std.net

/// 准备发出去的信。
pub record Letter {
    /// 内容。
    body: String
}

/// 发信。
strand Mail @1 {
    need http: net.Http@1
    keep sent: I64 = 0

    /// 发一封信，先给人看。
    /// body: 内容
    tool send(body: String) -> Preview[Letter] {
        draft {
            return Letter { body: body }
        }
        apply(letter) {
            log("发出：\{letter.body}")
            set sent = sent + 1
        }
    }

    /// 发了几封。
    tool count() -> I64 {
        return sent
    }
}
"#;

/// 要用户点头的两种情况：联网，和应用自己规定先给人看的操作。
fn asking() -> Vec<Turn> {
    let send = ("call_tool", json!({"strand": "mail.Mail", "tool": "send", "args": {"body": "你好"}}));
    let count = ("call_tool", json!({"strand": "mail.Mail", "tool": "count"}));
    vec![
        ("", vec![("open_app", json!({"name": "mail", "create": true}))]),
        (
            "",
            vec![
                ("write_file", json!({"path": "x.pack", "content": MAIL_PACK})),
                ("write_file", json!({"path": "mail.x", "content": MAIL})),
            ],
        ),
        ("", vec![("run", json!({}))]),
        ("", vec![("run", json!({}))]),
        ("", vec![send.clone()]),
        ("", vec![send, count, ("run", json!({}))]),
        ("好了。", vec![]),
    ]
}

/// 依次按这些按钮，返回问过的话和发给大模型的全部内容。
async fn answers(press: &[usize]) -> (Vec<String>, String) {
    let (url, seen) = model(Kind::Anthropic, asking()).await;
    let service = Service { kind: Kind::Anthropic, url, model: "m".into(), key: None, effort: None };
    Settings { model: Some(service), voice: None }.save().unwrap();
    let (say, mut heard) = mpsc::unbounded_channel();
    let (to, hear) = mpsc::unbounded_channel();
    let talk = Talk::new(move |e| say.send(e).unwrap_or(()), hear);
    let page = tokio::task::LocalSet::new();
    let asked = page
        .run_until(async move {
            let worker = tokio::task::spawn_local(serve(talk));
            to.send(Command::Submit("做一个发信的应用".into())).unwrap();
            let (mut asked, mut said, mut press) = (Vec::new(), String::new(), press.iter());
            loop {
                let e = tokio::time::timeout(Duration::from_secs(60), heard.recv()).await;
                match e.expect("没有动静了").unwrap() {
                    Event::Say(s) if s == "好了。" => break,
                    Event::Say(s) => said = s,
                    Event::Buttons(b) => {
                        let ids: Vec<_> = b
                            .iter()
                            .filter_map(|(_, a)| match a {
                                Action::Answer(id, n) => Some((*id, *n)),
                                _ => None,
                            })
                            .collect();
                        if let Some((id, _)) = ids.first() {
                            asked.push(said.clone());
                            let n = *press.next().unwrap_or_else(|| panic!("多问了：{said}"));
                            to.send(Command::Answer(*id, n)).unwrap();
                        }
                    }
                    _ => {}
                }
            }
            drop(to);
            worker.await.unwrap();
            asked
        })
        .await;
    let seen = seen.lock().unwrap();
    (asked, seen.last().unwrap()["messages"].to_string())
}

fn anthropic(turn: &Turn, n: usize) -> String {
    let mut events = vec![json!({"type": "message_start", "message": {
        "id": format!("msg_{n}"), "type": "message", "role": "assistant", "model": "m",
        "content": [], "stop_reason": null, "stop_sequence": null,
        "usage": {"input_tokens": 10, "output_tokens": 1},
    }})];
    let mut at = 0;
    if !turn.0.is_empty() {
        events.push(json!({"type": "content_block_start", "index": at, "content_block": {"type": "text", "text": ""}}));
        events.push(json!({"type": "content_block_delta", "index": at, "delta": {"type": "text_delta", "text": turn.0}}));
        events.push(json!({"type": "content_block_stop", "index": at}));
        at += 1;
    }
    for (name, input) in &turn.1 {
        events.push(json!({"type": "content_block_start", "index": at, "content_block":
            {"type": "tool_use", "id": format!("t{n}_{at}"), "name": name, "input": {}}}));
        let text: Vec<char> = input.to_string().chars().collect();
        for part in text.chunks(40) {
            let part: String = part.iter().collect();
            events.push(json!({"type": "content_block_delta", "index": at,
                "delta": {"type": "input_json_delta", "partial_json": part}}));
        }
        events.push(json!({"type": "content_block_stop", "index": at}));
        at += 1;
    }
    let stop = if turn.1.is_empty() { "end_turn" } else { "tool_use" };
    events.push(json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null},
        "usage": {"output_tokens": 20}}));
    events.push(json!({"type": "message_stop"}));
    events
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect()
}

fn openai(turn: &Turn, n: usize) -> String {
    let mut out = String::new();
    let mut send = |delta: Value, finish: Value| {
        let v = json!({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
        out.push_str(&format!("data: {v}\n\n"));
    };
    send(json!({"role": "assistant", "content": null, "reasoning_content": "想"}), Value::Null);
    send(json!({"content": turn.0}), Value::Null);
    for (i, (name, input)) in turn.1.iter().enumerate() {
        send(
            json!({"tool_calls": [{"index": i, "id": format!("t{n}_{i}"), "type": "function",
                "function": {"name": name, "arguments": ""}}]}),
            Value::Null,
        );
        let text: Vec<char> = input.to_string().chars().collect();
        for part in text.chunks(40) {
            let part: String = part.iter().collect();
            send(json!({"tool_calls": [{"index": i, "function": {"arguments": part}}]}), Value::Null);
        }
    }
    send(json!({}), if turn.1.is_empty() { json!("stop") } else { json!("tool_calls") });
    out + "data: [DONE]\n\n"
}

/// 按剧本回答，记下收到的请求。
async fn model(kind: Kind, turns: Vec<Turn>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::<Mutex<Vec<Value>>>::default();
    let log = seen.clone();
    tokio::spawn(async move {
        for (n, turn) in turns.iter().enumerate() {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            let body = loop {
                let mut part = [0; 65536];
                let got = s.read(&mut part).await.unwrap();
                data.extend_from_slice(&part[..got]);
                let Some(head) = data.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let text = String::from_utf8_lossy(&data[..head]).to_ascii_lowercase();
                let length = text.split("content-length: ").nth(1).unwrap();
                let length: usize = length.lines().next().unwrap().trim().parse().unwrap();
                if data.len() >= head + 4 + length {
                    break data[head + 4..].to_vec();
                }
            };
            log.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
            let answer = match kind {
                Kind::Anthropic => anthropic(turn, n),
                Kind::OpenAi => openai(turn, n),
            };
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
            s.write_all(head.as_bytes()).await.unwrap();
            // 断在汉字中间也要能读。
            for part in answer.as_bytes().chunks(997) {
                s.write_all(part).await.unwrap();
            }
        }
    });
    (url, seen)
}

async fn talk_through(kind: Kind) {
    let (url, seen) = model(kind, script()).await;
    let service =
        Service { kind, url, model: "m".into(), key: None, effort: None };
    Settings { model: Some(service), voice: None }.save().unwrap();
    let (say, mut heard) = mpsc::unbounded_channel();
    let (to, hear) = mpsc::unbounded_channel();
    let talk = Talk::new(move |e| say.send(e).unwrap_or(()), hear);
    let page = tokio::task::LocalSet::new();
    page.run_until(async move {
        let worker = tokio::task::spawn_local(serve(talk));
        to.send(Command::Submit("做一个计数的网页".into())).unwrap();
        let mut events = Vec::new();
        loop {
            let e = tokio::time::timeout(Duration::from_secs(60), heard.recv())
                .await
                .unwrap_or_else(|_| panic!("没有动静了：{events:#?}"))
                .unwrap();
            println!("{e:?}");
            let end = matches!(&e, Event::Buttons(b) if matches!(b.first(), Some((_, Action::Open(_)))));
            let gave_up = matches!(&e, Event::Say(s) if s.contains("没有做完"));
            events.push(e);
            assert!(!gave_up, "{events:#?}");
            if end {
                break;
            }
        }
        assert!(events.contains(&Event::Mode(Mode::Working)));
        assert!(events.iter().any(|e| matches!(e, Event::Step(s) if s == "正在写 web.x")));
        assert!(events.contains(&Event::Say("做好了，按“打开应用”就能用。".into())));
        let shown = reqwest::Client::builder().no_proxy().build().unwrap();
        let shown = shown.get("http://127.0.0.1:8793/").send().await.unwrap().text().await.unwrap();
        assert_eq!(shown, "第二版 1", "换了新版本，数据还在");
        drop(to);
        worker.await.unwrap();
    })
    .await;
    let seen = seen.lock().unwrap();
    let all = seen.last().unwrap()["messages"].to_string();
    assert!(all.contains("X0320"), "类型错误要告诉大模型：{all}");
    assert!(all.contains("检查通过"));
    if let Kind::OpenAi = kind {
        // DeepSeek 少收到一条思考内容就不接受请求。
        let last = seen.last().unwrap()["messages"].as_array().unwrap();
        for m in last.iter().filter(|m| m["role"] == "assistant") {
            assert_eq!(m["reasoning_content"], "想");
        }
    }
    // 只往后加，不改前面的，缓存才有用。
    for pair in seen.windows(2) {
        let (a, b) = (&pair[0]["messages"], &pair[1]["messages"]);
        let (a, b) = (a.as_array().unwrap(), b.as_array().unwrap());
        assert_eq!(a[..], b[..a.len()]);
    }
}

fn home(name: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("XIDE_HOME", dir);
    if std::env::var_os("XIDE_BIN").is_none() {
        let bin = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/debug");
        std::env::set_var("XIDE_BIN", bin);
    }
}

/// 环境变量是整个进程的，所以放在一个测试里先后做。
#[tokio::test]
async fn makes_an_app() {
    home("claude");
    talk_through(Kind::Anthropic).await;
    home("openai");
    talk_through(Kind::OpenAi).await;

    home("asking");
    // 第一次不同意联网，第二次同意；第一封信不同意发，第二封同意。同意过的不再问。
    let (asked, all) = answers(&[1, 0, 1, 0]).await;
    assert_eq!(asked.len(), 4, "{asked:?}\n{all}");
    assert!(asked[0].contains("mail.example.com"), "{asked:?}");
    assert_eq!(asked[0], asked[1]);
    assert!(asked[2].contains("body：你好"), "{asked:?}");
    assert!(all.contains("用户不同意连接"), "{all}");
    assert!(all.contains("用户不同意，没有执行"), "{all}");
    assert!(all.contains("用户同意了，已经执行"), "{all}");
}
