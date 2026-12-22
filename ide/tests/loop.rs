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
    send(json!({"role": "assistant", "content": turn.0}), Value::Null);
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
}
