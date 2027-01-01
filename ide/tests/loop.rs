//! 整条路走一遍：假的大模型服务，真的 `x`、`xhost`、应用的窗口（放在屏幕外面）。
#![cfg(windows)]
//! 要先在仓库根目录编译好 `x`、`xhost`、`xtest`，或者用 `XIDE_BIN` 指到别处。

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{json, Value};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use xide::{
    agent::{serve, Talk},
    apps::shelf,
    payload::Package,
    screen::{hidden, Pages, Which},
    settings::{Chosen, Kind, Settings, Vendor},
    setup,
    ui::{Action, Command, Event, Mode},
};

/// 大模型的一轮：说什么，调用哪些工具。
type Turn = (&'static str, Vec<(&'static str, Value)>);

const PACK: &str = "pack counter @0.1.0\n";
const LOGIC: &str = r#"/// 计数。
strand Counter @1 {
    keep count: I64 = 0

    /// 加一，返回现在是几。
    tool add() -> I64 {
        set count = count + 1
        return count
    }

    /// 现在是几。
    tool now() -> I64 {
        return count
    }
}
"#;
const LOOK: &str = r#"{"title": "计数器", "width": 300, "height": 200}"#;
const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8">
<p>第一版 <b id="n"></b></p>
<button id="add">加一</button>
<script src="main.js"></script>
"#;
const SCRIPT: &str = r#"const n = document.getElementById("n");
x.call("now").then((v) => (n.textContent = v));
document.getElementById("add").onclick = async () => (n.textContent = await x.call("add"));
"#;

/// 在 IDE 里从头做一个，做好以后打开。
fn script() -> Vec<Turn> {
    let write = |path: &str, content: &str| {
        ("write_file", json!({"path": path, "content": content}))
    };
    vec![
        ("", vec![("open_app", json!({"name": "counter", "create": true}))]),
        ("", vec![("plan", json!({"steps": [{"text": "写计数"}, {"text": "写界面"}]}))]),
        (
            "先写文件",
            vec![
                write("x.pack", PACK),
                write("counter.x", &LOGIC.replacen("-> I64 {", "-> String {", 1)),
                write("main.py", "print(1)"),
                write("ui/app.json", LOOK),
                write("ui/index.html", PAGE),
                write("ui/main.js", "localStorage.a = 1"),
            ],
        ),
        ("", vec![("edit_file", json!({"path": "counter.x", "old": "-> String {", "new": "-> I64 {"}))]),
        // 还没有试过，不让交付。
        ("", vec![("deliver", json!({"said": "好了"}))]),
        // main.js 没写进去，试运行时要发现。
        ("", vec![("test", json!({})), ("run", json!({}))]),
        ("", vec![write("ui/main.js", SCRIPT)]),
        ("", vec![("test", json!({})), ("run", json!({}))]),
        ("", vec![("try_ui", json!({"code": "await ui.click('加一'); await ui.click('加一')"}))]),
        ("", vec![("call_tool", json!({"strand": "counter.Counter", "tool": "add"})), ("look", json!({}))]),
        ("", vec![("deliver", json!({"said": "计数器做好了，按“加一”就行。"}))]),
    ]
}

/// 在做好的应用里改自己：换上去以后数据还在。
fn change() -> Vec<Turn> {
    vec![
        ("", vec![("edit_file", json!({"path": "ui/index.html", "old": "第一版", "new": "第二版"}))]),
        ("", vec![("test", json!({})), ("run", json!({}))]),
        ("", vec![("try_ui", json!({"code": "await ui.click('加一')"})), ("look", json!({"dark": true}))]),
        ("", vec![("deliver", json!({"said": "改好了。"}))]),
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
                ("write_file", json!({"path": "ui/app.json", "content": LOOK.replace("计数器", "发信")})),
                ("write_file", json!({"path": "ui/index.html", "content": "<p>发信</p>"})),
            ],
        ),
        ("", vec![("run", json!({}))]),
        ("", vec![("run", json!({}))]),
        ("", vec![send.clone()]),
        ("", vec![send, count, ("run", json!({}))]),
        // 没有交付就想结束，会提醒两次。
        ("好了。", vec![]),
        ("好了。", vec![]),
        ("好了。", vec![]),
    ]
}

const NOTE: &str = r#"/// 便签。
strand Note @1 {
    keep text: String = ""

    /// 记下。
    /// new: 内容
    tool put(new: String) {
        set text = copy(new)
    }
}
"#;

/// 计划、帮手、技能、定时、附件这些。
fn abilities() -> Vec<Turn> {
    let write = |path: &str, content: &str| {
        ("write_file", json!({"path": path, "content": content}))
    };
    let look = |title: &str| json!({"title": title, "task": format!("看看{title}")});
    vec![
        // 定时的事先到点。
        ("该喝水了。", vec![]),
        ("", vec![("open_app", json!({"name": "note", "create": true})), write("x.pack", "pack note @0.1.0\n")]),
        ("", vec![("propose_plan", json!({"text": "先写便签，再写界面。"}))]),
        (
            "",
            vec![
                write("x.pack", "pack note @0.1.0\n"),
                write("note.x", NOTE),
                ("save_skill", json!({"name": "周报", "about": "写周报时用", "text": "先列做完的事。"})),
                ("schedule", json!({"action": "add", "task": "收拾桌子", "daily_at": "18:00"})),
            ],
        ),
        ("", vec![("helpers", json!({"tasks": [look("天气"), look("交通")]}))]),
        ("帮手查到了一样。", vec![]),
        ("帮手又查到了一样。", vec![]),
        ("", vec![("helpers", json!({"tasks": [{"title": "写界面", "task": "写 ui/index.html", "writes": true}]}))]),
        ("", vec![write("ui/index.html", "<p>便签</p>"), ("deliver", json!({"said": "好"}))]),
        ("界面写好了。", vec![]),
        ("第一次。", vec![]),
        ("第一次。", vec![]),
        ("第一次。", vec![]),
        ("", vec![
            ("use_skill", json!({"name": "周报"})),
            ("edit_file", json!({"path": "note.x", "old": "/// 便签。", "new": "/// 周报。"})),
        ]),
        ("第二次。", vec![]),
        ("第二次。", vec![]),
        ("第二次。", vec![]),
        ("看到了。", vec![]),
    ]
}

async fn use_abilities() {
    let (url, seen) = model(Kind::Anthropic, abilities()).await;
    model_is(Kind::Anthropic, url);
    let home = xide::settings::home();
    let soon = xide::clock::now() + 1;
    std::fs::create_dir_all(home.join("memory")).unwrap();
    let timers = json!([{"id": 1, "task": "提醒我喝水", "next": soon}]).to_string();
    std::fs::write(home.join("memory/_ide.timers.json"), timers).unwrap();
    let source = home.join("apps/note/note.x");
    let page = tokio::task::LocalSet::new();
    page.run_until(async {
        let mut s = scene(None);
        s.until(|e| is_say(e, "该喝水了。")).await;
        s.to.send(Command::Submit("/计划 做一个便签".into())).unwrap();
        s.until(|e| is_say(e, "先写便签，再写界面。")).await;
        assert!(!source.exists(), "点头以前不动手");
        s.to.send(Command::Answer(1, 0)).unwrap();
        let events = s.until(|e| is_say(e, "第一次。")).await;
        let helping = |e: &Event| matches!(e, Event::Step(t) if t == "2 个帮手在做：天气、交通");
        assert!(events.iter().any(helping), "{events:#?}");
        // 这个应用是这次新建的，没有更早的样子。
        s.to.send(Command::Submit("/撤回".into())).unwrap();
        s.until(|e| matches!(e, Event::Say(t) if t.starts_with("没有撤回"))).await;

        s.to.send(Command::Submit("/周报 写一份".into())).unwrap();
        s.until(|e| is_say(e, "第二次。")).await;
        assert!(std::fs::read_to_string(&source).unwrap().contains("周报"));
        s.to.send(Command::Submit("/undo".into())).unwrap();
        s.until(|e| matches!(e, Event::Say(t) if t.starts_with("代码已经换回"))).await;
        assert!(std::fs::read_to_string(&source).unwrap().contains("便签"));

        let picture = home.join("a.png");
        std::fs::write(&picture, [0x89, b'P', b'N', b'G']).unwrap();
        s.to.send(Command::Files(vec![picture])).unwrap();
        s.to.send(Command::Submit("看这张图".into())).unwrap();
        s.until(|e| is_say(e, "看到了。")).await;
        s.to.send(Command::Submit("/定时".into())).unwrap();
        s.until(|e| matches!(e, Event::Say(t) if t.contains("每天 18:00：收拾桌子"))).await;
        s.close().await;
    })
    .await;
    // 关掉再打开，说一声就接着上次的对话。
    page.run_until(async {
        let mut s = scene(None);
        s.to.send(Command::Submit("/继续".into())).unwrap();
        s.until(|e| is_say(e, "接上了。上次你说的是：看这张图")).await;
        s.close().await;
    })
    .await;
    let seen = seen.lock().unwrap();
    let all = seen.last().unwrap()["messages"].to_string();
    for part in [
        "提醒我喝水",
        "用户要先看计划。先用 propose_plan",
        "用户同意了，照着做",
        "帮手查到了一样。",
        "帮手又查到了一样。",
        "# 写界面\\n\\n界面写好了。",
        "先列做完的事。",
        "用户撤回了上一次改动",
        "用户附上的图",
        "image/png",
    ] {
        assert!(all.contains(part), "{part}：{all}");
    }
    // 帮手看不到主对话，只有看的工具；要写文件的才有写的工具，都不能交付。
    let tools = |n: usize| seen[n]["tools"].to_string();
    assert!(!seen[5]["messages"].to_string().contains("便签"), "{}", seen[5]["messages"]);
    assert!(!tools(5).contains("write_file") && tools(5).contains("search_web"));
    assert!(tools(8).contains("write_file") && !tools(8).contains("\"deliver\""));
    let helped = seen[9]["messages"].to_string();
    assert!(helped.contains("你没有 deliver 这个工具"), "{helped}");
}

/// 依次按这些按钮，返回问过的话和发给大模型的全部内容。
async fn answers(press: &[usize]) -> (Vec<String>, String) {
    let (url, seen) = model(Kind::Anthropic, asking()).await;
    model_is(Kind::Anthropic, url);
    let page = tokio::task::LocalSet::new();
    let asked = page
        .run_until(async move {
            let mut s = scene(None);
            s.to.send(Command::Submit("做一个发信的应用".into())).unwrap();
            let asked = s.answer(press).await;
            s.close().await;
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

/// 收一个请求，返回它的内容。
async fn request(s: &mut TcpStream) -> Value {
    let mut data = Vec::new();
    loop {
        let mut part = [0; 65536];
        let got = s.read(&mut part).await.unwrap();
        if got == 0 {
            return Value::Null;
        }
        data.extend_from_slice(&part[..got]);
        let Some(head) = data.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
        let text = String::from_utf8_lossy(&data[..head]).to_ascii_lowercase();
        let length = text.split("content-length: ").nth(1).and_then(|l| l.lines().next());
        let length: usize = length.map_or(0, |l| l.trim().parse().unwrap());
        if data.len() >= head + 4 + length {
            return serde_json::from_slice(&data[head + 4..]).unwrap_or_default();
        }
    }
}

/// 假的 MCP 服务，只有一个工具。
async fn connector() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let asked = request(&mut s).await;
            let result = match asked["method"].as_str() {
                Some("initialize") => json!({
                    "protocolVersion": asked["params"]["protocolVersion"],
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "notes", "version": "1"},
                }),
                Some("tools/list") => json!({"tools": [{
                    "name": "find_note", "description": "找一条笔记。",
                    "inputSchema": {"type": "object", "properties": {"word": {"type": "string"}}},
                }]}),
                Some("tools/call") => {
                    let word = asked["params"]["arguments"]["word"].as_str().unwrap();
                    json!({"content": [{"type": "text", "text": format!("笔记里的{word}在第三页")}]})
                }
                _ => Value::Null,
            };
            let (head, body) = if result.is_null() {
                ("202 Accepted", String::new())
            } else {
                ("200 OK", json!({"jsonrpc": "2.0", "id": asked["id"], "result": result}).to_string())
            };
            let head = format!(
                "HTTP/1.1 {head}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all((head + &body).as_bytes()).await;
        }
    });
    url
}

/// 只有一页、写着一行英文的 PDF。
fn pdf(text: &str) -> Vec<u8> {
    let page = format!("BT /F1 24 Tf 40 100 Td ({text}) Tj ET");
    let parts = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{page}\nendstream", page.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    let (mut out, mut at) = (String::from("%PDF-1.4\n"), Vec::new());
    for (n, part) in parts.iter().enumerate() {
        at.push(out.len());
        out.push_str(&format!("{} 0 obj\n{part}\nendobj\n", n + 1));
    }
    let table = out.len();
    out.push_str("xref\n0 6\n0000000000 65535 f \n");
    out.extend(at.iter().map(|a| format!("{a:010} 00000 n \n")));
    out.push_str(&format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"));
    out.into_bytes()
}

/// 命令行、外面的工具、查代码、PDF。
fn reaching(connector: &str, paper: &Path) -> Vec<Turn> {
    let command = |line: &str| ("command", json!({"command": line, "why": "试一试"}));
    let hello = "Write-Output ('你' + '好'); (Get-Command x).Name";
    vec![
        (
            "",
            vec![
                ("open_app", json!({"name": "note", "create": true})),
                ("write_file", json!({"path": "x.pack", "content": "pack note @0.1.0\n"})),
                ("write_file", json!({"path": "note.x", "content": NOTE})),
            ],
        ),
        ("", vec![("find_code", json!({"action": "references", "path": "note.x", "line": 3, "name": "text"}))]),
        ("", vec![command(hello), command(hello)]),
        ("", vec![command("python a.py"), command("Remove-Item 没有.txt")]),
        ("", vec![("connectors", json!({"action": "add", "name": "notes", "url": connector, "why": "找笔记"}))]),
        (
            "",
            vec![
                ("use_connector", json!({"name": "notes", "tool": "find_note", "args": {"word": "密码本"}, "why": "找笔记"})),
                ("read_computer_file", json!({"path": paper})),
                ("read_computer_file", json!({"path": paper, "pages": "1", "picture": true})),
            ],
        ),
        ("好了。", vec![]),
        ("好了。", vec![]),
        ("好了。", vec![]),
        // 放手以后不再问。放到后台的做完了，叫它接着做。
        ("", vec![(
            "command",
            json!({"command": "Start-Sleep 2; Write-Output ('慢' + '慢来')", "why": "慢慢做", "wait_seconds": 0}),
        )]),
        ("先这样。", vec![]),
        ("先这样。", vec![]),
        ("先这样。", vec![]),
        ("", vec![("command_output", json!({"id": 1}))]),
        ("后台的做完了。", vec![]),
        ("后台的做完了。", vec![]),
        ("后台的做完了。", vec![]),
    ]
}

async fn use_computer() {
    let home = xide::settings::home();
    std::fs::create_dir_all(&home).unwrap();
    let paper = home.join("paper.pdf");
    std::fs::write(&paper, pdf("Hello from page one")).unwrap();
    let turns = reaching(&connector().await, &paper);
    // 依次是：运行命令、删文件的命令、接工具、用工具。同样的命令第二次不问，python 直接拒绝。
    let (url, seen) = model(Kind::Anthropic, turns).await;
    model_is(Kind::Anthropic, url);
    let page = tokio::task::LocalSet::new();
    let asked = page
        .run_until(async {
            let mut s = scene(None);
            s.to.send(Command::Files(vec![paper])).unwrap();
            s.to.send(Command::Submit("试试各种本事".into())).unwrap();
            let asked = s.answer(&[1, 1, 0, 0]).await;
            s.to.send(Command::Submit("/接工具".into())).unwrap();
            s.until(|e| matches!(e, Event::Say(t) if t.starts_with("notes　http://127.0.0.1"))).await;
            s.to.send(Command::Submit("/放手".into())).unwrap();
            s.to.send(Command::Submit("慢慢做一件事".into())).unwrap();
            s.until(|e| is_say(e, "先这样。")).await;
            let events = s.until(|e| is_say(e, "后台的做完了。")).await;
            assert!(events.contains(&Event::Show), "{events:#?}");
            s.close().await;
            asked
        })
        .await;
    assert_eq!(asked.len(), 4, "{asked:#?}");
    assert!(asked[0].contains("用来试一试") && asked[0].contains("Write-Output"), "{}", asked[0]);
    assert!(asked[1].contains("注意：") && asked[1].contains("删"), "{}", asked[1]);
    assert!(asked[2].contains("“notes”") && asked[2].contains("127.0.0.1"), "{}", asked[2]);
    assert!(asked[3].contains("find_note") && asked[3].contains("密码本"), "{}", asked[3]);
    let seen = seen.lock().unwrap();
    let all = seen.last().unwrap()["messages"].to_string();
    for part in [
        "note.x:8 set text",
        "你好\\nx.exe",
        "cannot run python",
        "用户不让运行",
        "接上了，它有这些工具",
        "找一条笔记。",
        "笔记里的密码本在第三页",
        "Hello from page one",
        "第 1 页",
        "还在运行，编号 1",
        "后台的命令 1 做完了，退出码 0",
        "慢慢来",
    ] {
        assert!(all.contains(part), "{part}：{all}");
    }
    assert_eq!(all.matches("你好").count(), 2, "同样的命令第二次直接运行：{all}");
}

const ALBUM: &str = r#"use std.fs
use std.process
use std.text

/// 相册。没选文件夹时它先等着。
strand Album @1 {
    need photos: fs.Folder@1

    /// 里面有几个文件。
    tool count() -> Result[I64, fs.FsErr] {
        const all = photos.list("")?
        return ok(all.len())
    }

    /// 写一份说明。
    tool describe() -> Result[Unit, fs.FsErr] uses fire {
        fire photos.write(path: "说明.txt", data: "好".bytes())?
            compensate none
        return ok(())
    }
}

/// 用别的程序排序。
strand Sorter @1 {
    need sort: process.Program@1

    /// 排好的几行。
    /// lines: 几行
    tool sorted(lines: List[String]) -> Result[String, process.ProcessErr] uses fire {
        // 给 Windows sort.exe 传 CRLF，避免只有 LF 的短输入被误读。
        const input = text.join(parts: lines, sep: "\r\n")
        const call = process.Call { args: [], folder: none, input: "\{input}\r\n".bytes(), limit: 10s }
        const done = fire sort.run(call)?
            compensate none
        return ok(text.replace(s: text.decode_lossy(done.out), old: "\r", new: ""))
    }
}

/// 看过几次，和文件夹没有关系。
strand Visits @1 {
    keep times: I64 = 0

    /// 又看了一次。
    tool visit() -> I64 {
        set times = times + 1
        return times
    }
}
"#;
const ALBUM_PAGE: &str = r#"<!doctype html>
<meta charset="utf-8">
<p id="where"></p>
<button id="pick">选文件夹</button>
<button id="write">写说明</button>
<button id="stop">不用了</button>
<script src="main.js"></script>
"#;
const ALBUM_SCRIPT: &str = r#"const $ = (id) => document.getElementById(id);
const show = async () => {
  const times = await x.call("visit");
  const now = await x.picked("photos");
  if (!now) return void ($("where").textContent = `第 ${times} 次，还没有选`);
  const n = await x.call("count");
  $("where").textContent = `第 ${times} 次，${now.folder.split("\\").pop()} 有 ${n.ok} 个，${now.write ? "能改" : "只能看"}`;
};
const on = (id, what) => ($(id).onclick = () => what().then(show).catch((e) => ($("where").textContent = e.message)));
on("pick", () => x.pick("photos", { write: true }));
on("write", async () => {
  const done = await x.call("describe");
  if (done.err) throw new Error(JSON.stringify(done.err));
});
on("stop", () => x.unpick("Album.photos"));
show();
"#;

/// 要用户选文件夹的软件。
fn album() -> Vec<Turn> {
    let write = |path: &str, content: &str| {
        ("write_file", json!({"path": path, "content": content}))
    };
    let files = json!([
        {"need": "photos", "path": "海.txt", "text": "浪"},
        {"need": "photos", "path": "山/顶.txt", "text": "风"},
    ]);
    let bad = json!([{"need": "photos", "path": "../x.txt", "text": ""}]);
    let program = |name: &str| json!([{"need": "Sorter.sort", "program": name, "why": "把几行字排好"}]);
    vec![
        ("", vec![("open_app", json!({"name": "album", "create": true}))]),
        (
            "",
            vec![
                write("x.pack", "pack album @0.1.0\n"),
                write("album.x", ALBUM),
                write("ui/app.json", r#"{"title": "相册", "width": 300, "height": 200}"#),
                write("ui/index.html", ALBUM_PAGE),
                write("ui/main.js", ALBUM_SCRIPT),
            ],
        ),
        ("", vec![("run", json!({}))]),
        ("", vec![("run", json!({"programs": program("python")}))]),
        ("", vec![("run", json!({"programs": program("sort"), "files": bad}))]),
        ("", vec![("test", json!({})), ("run", json!({"programs": program("sort"), "files": files}))]),
        ("", vec![("try_ui", json!({"code": "return await x.call('sorted', {lines: ['b', 'a']})"}))]),
        ("", vec![("try_ui", json!({"code": "await ui.click('写说明')"}))]),
        ("", vec![("try_ui", json!({"code": "await ui.click('选文件夹'); await ui.wait(500)"}))]),
        ("", vec![("try_ui", json!({"code": "await ui.click('写说明'); await ui.wait(500)"})), ("look", json!({}))]),
        ("", vec![("deliver", json!({"said": "相册做好了。"}))]),
    ]
}

async fn make_album() {
    let (url, seen) = model(Kind::Anthropic, album()).await;
    model_is(Kind::Anthropic, url);
    let page = tokio::task::LocalSet::new();
    page.run_until(async {
        let mut s = scene(None);
        s.to.send(Command::Submit("做一个相册".into())).unwrap();
        // 用哪个程序问一次，后面不再问。
        let asked = |e: &Event| matches!(e, Event::Buttons(b) if b.iter().any(|b| matches!(b.1, Action::Answer(..))));
        let mut events = s.until(asked).await;
        let Some(Event::Buttons(b)) = events.pop() else { panic!() };
        let Action::Answer(id, _) = b[0].1 else { panic!("{b:?}") };
        let said = events.iter().rev().find_map(|e| if let Event::Say(t) = e { Some(t.clone()) } else { None });
        assert!(said.as_ref().is_some_and(|t| t.contains("sort.exe，用来把几行字排好")), "{said:?}");
        s.to.send(Command::Answer(id, 0)).unwrap();
        let events = s.until(|e| *e == Event::Quit).await;
        assert!(!events.iter().any(asked), "{events:#?}");
        s.close().await;
    })
    .await;
    let seen = seen.lock().unwrap();
    let all = seen.last().unwrap()["messages"].to_string();
    for part in [
        "`../x.txt` 不行",
        "album.Sorter 的 `need sort` 要一个程序",
        "不能启动 python",
        "返回：{\\\"ok\\\":\\\"a\\\\nb\\\\n\\\"}",
        "第 1 次，还没有选",
        "album.Album：missing dependency photos",
        "describe 现在用不了，可能要先选好文件夹",
        "第 2 次，album.Album.photos 有 2 个，能改",
        "第 3 次，album.Album.photos 有 3 个，能改",
        "album.Album.photos/山/顶.txt（3 字节）",
        "album.Album.photos/说明.txt（3 字节）",
    ] {
        assert!(all.contains(part), "{part}：{all}");
    }
    assert!(xide::win::close_app("album"), "打开的相册没有关掉");
}

/// 扮演相册：用户选一个真的文件夹，关掉再开还在，不用了就收回。
async fn use_album() {
    let exe = shelf().join("相册.exe");
    let package: &'static Package = Box::leak(Box::new(Package::read(&exe).unwrap()));
    let exe: &'static Path = Box::leak(exe.into_boxed_path());
    let mine = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("我的照片");
    let _ = std::fs::remove_dir_all(&mine);
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("a.jpg"), "a").unwrap();
    let page = tokio::task::LocalSet::new();
    // 依次按这几个按钮，返回每次以后显示的话。
    let press = |buttons: Vec<&'static str>| async move {
        let mut s = scene(Some((package, exe)));
        s.until(|e| is_say(e, "相册做好了。")).await;
        // 等它把刚打开时的样子显示完。
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let mut seen = Vec::new();
        for id in buttons {
            if !id.is_empty() {
                let code = format!("document.getElementById('{id}').click()");
                s.pages.script(Which::App, &code).await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(1200)).await;
            let text = "return document.getElementById('where').textContent";
            let text = s.pages.script(Which::App, text).await.unwrap();
            seen.push(text.as_str().unwrap().split_once("，").map_or("", |t| t.1).to_string());
        }
        s.close().await;
        seen
    };
    // 没选（按了取消），然后选了放着我们自己数据的，都不放行。
    std::env::remove_var("XIDE_PICK");
    assert_eq!(page.run_until(press(vec!["", "pick"])).await, ["还没有选", "还没有选"]);
    std::env::set_var("XIDE_PICK", xide::settings::home());
    assert_eq!(page.run_until(press(vec!["pick"])).await, ["换一个文件夹"]);
    std::env::set_var("XIDE_PICK", &mine);
    let seen = page.run_until(press(vec!["pick", "write"])).await;
    assert_eq!(seen, ["我的照片 有 1 个，能改", "我的照片 有 2 个，能改"]);
    assert_eq!(std::fs::read_to_string(mine.join("说明.txt")).unwrap(), "好");
    // 关掉再开，不用再选。收回以后真的看不到了，再开也没有。
    let seen = page.run_until(press(vec!["", "stop"])).await;
    assert_eq!(seen, ["我的照片 有 2 个，能改", "还没有选"]);
    assert_eq!(page.run_until(press(vec![""])).await, ["还没有选"]);
    // 用户在对话里同意过的程序直接能用；收回以后可以自己再选一个，别的语言的不收。
    let path = std::env::var_os("PATH").unwrap();
    let sort = std::env::split_paths(&path).map(|d| d.join("sort.exe")).find(|p| p.is_file()).unwrap();
    let python = std::env::temp_dir().join("python.exe");
    std::fs::write(&python, "").unwrap();
    page.run_until(async {
        let mut s = scene(Some((package, exe)));
        s.until(|e| is_say(e, "相册做好了。")).await;
        let run = |code: &'static str| {
            let pages = s.pages.clone();
            async move { pages.script(Which::App, code).await }
        };
        let sorted = "return (await x.call('sorted', {lines: ['b', 'a']})).ok";
        assert_eq!(run(sorted).await.unwrap(), "a\nb\n");
        run("await x.unpick('sort')").await.unwrap();
        assert!(run(sorted).await.unwrap_err().contains("现在用不了"));
        std::env::set_var("XIDE_PICK", &python);
        assert!(run("return await x.pick('sort')").await.unwrap_err().contains("不能启动 python"));
        std::env::set_var("XIDE_PICK", &sort);
        let picked = run("await x.pick('sort'); return (await x.picked('sort')).program").await.unwrap();
        assert_eq!(picked, sort.to_str().unwrap());
        assert_eq!(run(sorted).await.unwrap(), "a\nb\n");
        s.close().await;
    })
    .await;
    std::env::set_var("XIDE_PICK", &mine);
    // 选好以后文件夹不见了，软件照样打得开。
    page.run_until(press(vec!["pick"])).await;
    std::fs::remove_dir_all(&mine).unwrap();
    assert_eq!(page.run_until(press(vec![""])).await, ["还没有选"]);
}

/// 按剧本回答，记下收到的请求。
async fn model(kind: Kind, turns: Vec<Turn>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::<Mutex<Vec<Value>>>::default();
    let log = seen.clone();
    tokio::spawn(async move {
        // 剧本用完了还来问，说明有一步没有做成。最后的几条说明原因。
        let over = ("没有做完，剧本完了", vec![]);
        for (n, turn) in turns.iter().chain(std::iter::repeat(&over)).enumerate() {
            let (mut s, _) = listener.accept().await.unwrap();
            let body = request(&mut s).await;
            if n >= turns.len() {
                let all = body["messages"].as_array().unwrap();
                println!("{:#?}", &all[all.len().saturating_sub(4)..]);
            }
            log.lock().unwrap().push(body);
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

/// 后台和假的用户：说一句话，听到 `end` 为止。
struct Scene {
    to: mpsc::UnboundedSender<Command>,
    heard: mpsc::UnboundedReceiver<Event>,
    worker: tokio::task::JoinHandle<()>,
    pages: Pages,
}

fn scene(app: Option<(&'static Package, &'static Path)>) -> Scene {
    let (say, heard) = mpsc::unbounded_channel();
    let (to, hear) = mpsc::unbounded_channel();
    let talk = Talk::new(move |e| say.send(e).unwrap_or(()), hear);
    let (wanted, calls) = mpsc::unbounded_channel();
    let folder = xide::settings::home().join("webview").join("test");
    let pages = hidden(folder, wanted);
    let opened = |done: Result<(), String>| done.unwrap();
    let worker = tokio::task::spawn_local(serve(talk, pages.clone(), calls, app, opened));
    Scene { to, heard, worker, pages }
}

impl Scene {
    async fn until(&mut self, end: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut events = Vec::new();
        loop {
            let e = tokio::time::timeout(Duration::from_secs(90), self.heard.recv())
                .await
                .unwrap_or_else(|_| panic!("没有动静了：{events:#?}"))
                .unwrap();
            println!("{e:?}");
            let gave_up = matches!(&e, Event::Say(s) if s.contains("没有做完"));
            let done = end(&e);
            events.push(e);
            assert!(!gave_up, "{events:#?}");
            if done {
                return events;
            }
        }
    }

    /// 听到“好了。”为止，依次按这些按钮。返回问过的话。
    async fn answer(&mut self, press: &[usize]) -> Vec<String> {
        let (mut asked, mut said, mut press) = (Vec::new(), String::new(), press.iter());
        loop {
            let e = tokio::time::timeout(Duration::from_secs(60), self.heard.recv()).await;
            match e.expect("没有动静了").unwrap() {
                Event::Say(text) if text == "好了。" => return asked,
                Event::Say(text) if text.contains("没有做完") => panic!("{text}"),
                Event::Say(text) => said = text,
                Event::Buttons(b) => {
                    let id = b.iter().find_map(|(_, a)| match a {
                        Action::Answer(id, _) => Some(*id),
                        _ => None,
                    });
                    if let Some(id) = id {
                        asked.push(said.clone());
                        let n = *press.next().unwrap_or_else(|| panic!("多问了：{said}"));
                        self.to.send(Command::Answer(id, n)).unwrap();
                    }
                }
                _ => {}
            }
        }
    }

    async fn close(self) {
        drop(self.to);
        self.worker.await.unwrap();
    }
}

fn model_is(kind: Kind, url: String) {
    let vendor = Vendor {
        id: "test".into(),
        from: None,
        name: "测试".into(),
        kind,
        url,
        key: false,
        effort: None,
        models: vec!["m".into()],
        voices: Vec::new(),
    };
    let model = Some(Chosen { vendor: vendor.id.clone(), model: "m".into() });
    Settings { vendors: vec![vendor], model, voice: None }.save().unwrap();
}

fn is_say(e: &Event, text: &str) -> bool {
    matches!(e, Event::Say(s) if s == text)
}

async fn talk_through(kind: Kind) {
    let (url, seen) = model(kind, script()).await;
    model_is(kind, url);
    let page = tokio::task::LocalSet::new();
    let events = page
        .run_until(async {
            let mut s = scene(None);
            s.to.send(Command::Submit("做一个计数器".into())).unwrap();
            let events = s.until(|e| *e == Event::Quit).await;
            s.close().await;
            events
        })
        .await;
    assert!(events.contains(&Event::Mode(Mode::Working)));
    assert!(events.contains(&Event::Plan("▸ 写计数\n· 写界面".into())));
    assert!(events.iter().any(|e| matches!(e, Event::Step(s) if s == "正在写 counter.x")));

    let seen = seen.lock().unwrap().clone();
    let all = seen.last().unwrap()["messages"].to_string();
    assert!(all.contains("X0320"), "类型错误要告诉大模型：{all}");
    assert!(all.contains("代码只用 X 写"), "别的语言写不进去：{all}");
    assert!(all.contains("界面不存数据"), "{all}");
    assert!(all.contains("还不能交付"), "{all}");
    assert!(all.contains("读不到 https://app.x/main.js"), "界面的错误要告诉大模型：{all}");
    assert!(all.contains("第一版 2"), "点了两下：{all}");
    assert!(all.contains("image/png"), "截图要给它看");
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

    // IDE 说过它已经打开。请它关掉。
    assert!(xide::win::close_app("counter"), "打开的应用没有关掉");
}

/// 接着上面做好的应用，在这里扮演它：改自己，换上去，再退回来。
async fn improve(kind: Kind) {
    let page = tokio::task::LocalSet::new();
    let exe = shelf().join("计数器.exe");
    let package: &'static Package = Box::leak(Box::new(Package::read(&exe).unwrap()));
    assert_eq!(package.about.version, 1);
    let (url, seen) = model(kind, change()).await;
    model_is(kind, url);
    let exe: &'static Path = Box::leak(exe.into_boxed_path());
    page.run_until(async {
        let mut s = scene(Some((package, exe)));
        s.until(|e| is_say(e, "计数器做好了，按“加一”就行。")).await;
        let shown = |pages: Pages| async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let text = pages.script(Which::App, "return document.body.innerText").await.unwrap();
            text.as_str().unwrap().split_whitespace().collect::<Vec<_>>().join(" ")
        };
        // 用户自己点一下。试运行时点的不算数。
        let click = "document.getElementById('add').click()";
        s.pages.script(Which::App, click).await.unwrap();
        let now = shown(s.pages.clone()).await;
        assert_eq!(now, "第一版 1 加一", "{:?}", s.pages.problems(Which::App));
        s.to.send(Command::Submit("把字改成第二版".into())).unwrap();
        s.until(|e| is_say(e, "改好了。")).await;
        assert_eq!(shown(s.pages.clone()).await, "第二版 1 加一", "换了新版本，数据还在");
        s.to.send(Command::Back).unwrap();
        s.until(|e| is_say(e, "已经退回第 1 版，数据都在。")).await;
        assert_eq!(shown(s.pages.clone()).await, "第一版 1 加一");
        s.close().await;
    })
    .await;
    assert_eq!(Package::read(exe).unwrap().about.version, 3, "新版本要存进 exe");
    // 关掉再打开，数据还在。
    page.run_until(async {
        let mut s = scene(Some((package, exe)));
        s.until(|e| is_say(e, "已经退回第 1 版，数据都在。")).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let count = "return document.getElementById('n').textContent";
        assert_eq!(s.pages.script(Which::App, count).await.unwrap(), "1");
        s.close().await;
    })
    .await;
    let first = seen.lock().unwrap()[0]["messages"].to_string();
    assert!(first.contains("做一个计数器"), "应用要记得在 IDE 里说过的话：{first}");
    assert!(first.contains("接着上次的对话"), "{first}");
    assert!(first.contains("界面不存数据"), "对话从 IDE 接着，做的时候碰到过什么也记得：{first}");
}

fn home(name: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("XIDE_HOME", dir);
}

/// 和发出去的一样，几个程序放在一个目录里。
fn programs() {
    let from = std::env::var_os("XIDE_BIN").map(PathBuf::from);
    let from = from.unwrap_or_else(|| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/debug")
    });
    let to = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bin");
    std::fs::create_dir_all(&to).unwrap();
    for name in ["x.exe", "xhost.exe", "xtest.exe"] {
        std::fs::copy(from.join(name), to.join(name)).unwrap();
    }
    std::fs::copy(env!("CARGO_BIN_EXE_xide"), to.join("xide.exe")).unwrap();
    std::env::set_var("XIDE_BIN", to);
    std::env::set_var("XIDE_HIDDEN", "1");
}

/// 不是真的 key。
const FAKE: &str = "not-a-real-key-1";

/// 假的厂商：列出模型，回答一句话，收一段声音。返回地址，和每次请求的第一行、带来的 key。
async fn vendor() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            let (mut got, mut part) = (Vec::new(), [0; 8192]);
            let head = loop {
                let n = s.read(&mut part).await.unwrap();
                got.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&got).to_ascii_lowercase();
                let Some(at) = text.find("\r\n\r\n") else { continue };
                let size = text.split("content-length: ").nth(1).and_then(|t| t.lines().next()?.parse().ok());
                if got.len() >= at + 4 + size.unwrap_or(0) {
                    break String::from_utf8_lossy(&got[..at]).into_owned();
                }
            };
            let key = head.lines().find(|l| l.to_ascii_lowercase().starts_with("authorization")).unwrap_or("没有 key");
            let first = head.lines().next().unwrap().to_string();
            log.lock().unwrap().push(format!("{first} {key}"));
            let done = "data: {\"choices\":[{\"delta\":{\"content\":\"能用\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
            let (status, body) = match first.split(' ').nth(1).unwrap() {
                _ if !key.ends_with(FAKE) => ("401 Unauthorized", "{}"),
                "/v1/models" => ("200 OK", r#"{"data":[{"id":"big"},{"id":"small"},{"id":"whisper-9"},{"id":"embed-1"}]}"#),
                "/v1/chat/completions" => ("200 OK", done),
                "/v1/audio/transcriptions" => ("200 OK", r#"{"text":""}"#),
                _ => ("404 Not Found", "{}"),
            };
            let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
            s.write_all((head + body).as_bytes()).await.unwrap();
        }
    });
    (url, seen)
}

/// 在看不见的窗口里，像用户一样把设置点一遍。
async fn use_setup() {
    let (url, seen) = vendor().await;
    let keys = || x_keys::Keys::open(&xide::settings::group()).unwrap();
    let page = tokio::task::LocalSet::new();
    page.run_until(async {
        let mut s = scene(None);
        // 第一次打开就说要先设置什么，给一个按钮。
        s.until(|e| matches!(e, Event::Buttons(b) if b.iter().any(|b| b.1 == Action::Settings))).await;
        s.pages.open(Which::Settings, setup::page()).await.unwrap();
        // 等到页面上有这些字，再点或者填。
        const HELP: &str = r#"
            const see = async (text) => {
              for (let i = 0; i < 200; i++) {
                if (document.body.innerText.includes(text)) return;
                await new Promise((r) => setTimeout(r, 50));
              }
              throw new Error(`没有等到“${text}”：${document.body.innerText}`);
            };
            const all = (tag, text) => [...document.querySelectorAll(tag)].filter((e) => e.innerText.includes(text));
            const press = async (text) => { await see(text); all("button", text)[0].click(); };
            const tick = async (text) => { await see(text); all(".list label", text)[0].querySelector("input").click(); };
            const type = (id, text) => (document.getElementById(id).value = text);
            const body = () => document.body.innerText.replace(/\s+/g, " ");
        "#;
        let mine = s.pages.clone();
        let run = |code: String| {
            let pages = mine.clone();
            async move { pages.script(Which::Settings, &format!("{HELP}\n{code}")).await.unwrap() }
        };
        // key 填错了：存得下，但是拿不到模型的列表，说清楚原因。
        let text = run(format!(
            "await see('先选一家'); await see('DeepSeek'); await press('别的厂商'); type('name', '假的一家'); \
             type('url', '{url}/chat/completions'); type('key', 'wrong-key-000'); await press('保存'); \
             await see('没有拿到模型的列表'); return body()"
        ))
        .await;
        assert!(text.as_str().unwrap().contains("key 不对"), "{text}");
        // 改对，勾两个模型，加一个语音的，再换成第二个，各试一下。
        let text = run(format!(
            "await press('改 key'); type('key', '{FAKE}'); await press('保存'); await see('small'); \
             const list = body(); await tick('big'); await tick('small'); await press('好了'); await see('big　在用'); \
             await press('small'); await see('small　在用'); return list"
        ))
        .await;
        let text = text.as_str().unwrap();
        assert!(!text.contains("whisper-9") && !text.contains("embed-1"), "不能写应用的先不列出来：{text}");
        let text = run(
            "all('button', '＋ 加')[1].click(); await tick('whisper-9'); await press('好了'); await see('whisper-9　在用'); \
             all('button', '试一下')[0].click(); await see('能用，它回答：能用'); \
             all('button', '试一下')[1].click(); await see('点麦克风说一句试试'); return document.body.innerHTML"
                .into(),
        )
        .await;
        assert!(!text.to_string().contains(FAKE), "窗口里不留 key");
        let settings = Settings::load().unwrap();
        assert_eq!(settings.chat().unwrap().model, "small");
        assert_eq!(settings.listener().unwrap().service.model, "whisper-9");
        assert_eq!(settings.vendors[0].url, url, "复制来的完整地址要去掉后面那一段");
        let file = std::fs::read_to_string(xide::settings::file()).unwrap();
        assert!(!file.contains(FAKE), "{file}");
        assert!(seen.lock().unwrap().iter().any(|l| l.starts_with("POST /v1/audio/transcriptions")));

        // 不用打开窗口，也能在对话里换。
        s.to.send(Command::Submit("/模型 big".into())).unwrap();
        s.until(|e| is_say(e, "好，换成 big（假的一家）。下一句从头开始一个新的对话。")).await;
        assert_eq!(Settings::load().unwrap().chat().unwrap().model, "big");
        s.to.send(Command::Submit("/模型".into())).unwrap();
        let asked = s.until(|e| matches!(e, Event::Buttons(b) if b.len() > 1)).await;
        let Some(Event::Buttons(all)) = asked.last() else { unreachable!() };
        let names: Vec<_> = all.iter().map(|b| b.0.as_str()).collect();
        assert_eq!(names, ["打开设置", "small（假的一家）", "不换"]);
        let Action::Answer(id, n) = all[1].1 else { panic!("{all:?}") };
        s.to.send(Command::Answer(id, n)).unwrap();
        s.until(|e| is_say(e, "好，换成 small（假的一家）。下一句从头开始一个新的对话。")).await;

        // 换了地址，原来的 key 不跟过去。删掉一家，key 也删掉。
        let text = run(
            "await press('改'); await see('接口'); type('url', 'https://b.example.com/v1'); await press('保存'); \
             await see('key 要重新填一次'); await press('返回'); await press('删掉'); await see('它的 key 也会'); \
             await press('删掉'); await see('先选一家'); return body()"
                .into(),
        )
        .await;
        assert!(text.as_str().unwrap().contains("智谱"));
        assert_eq!(Settings::load().unwrap(), Settings::default());
        assert!(keys().get("vendor-custom").unwrap().is_none());

        // 软件要用一个 key：弹出窗口，填好自己关掉；用户关掉就是不给。
        let ask = || setup::KeyAsk { name: "weather".into(), to: "a.example.com:443".into(), why: "查天气".into() };
        for (press, given) in [("存好", true), ("先不给", false)] {
            let fill = async {
                let code = format!(
                    "{HELP}\nawait see('查天气'); await see('a.example.com'); type('key', 'short'); \
                     if ({given}) {{ await press('存好'); await see('8 to 1280'); type('key', '{FAKE}') }} \
                     setTimeout(() => press('{press}'), 50)"
                );
                // 窗口还没建好时先等一下。
                for _ in 0..100 {
                    if s.pages.script(Which::Key, "return 1").await.is_ok() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                s.pages.script(Which::Key, &code).await.unwrap();
            };
            let (done, ()) = tokio::join!(s.pages.key(ask()), fill);
            assert_eq!(done.unwrap(), given);
            let stored = keys().get("weather").unwrap();
            assert_eq!(stored.map(|(k, to)| (k.expose() == FAKE, to)), given.then(|| (true, "a.example.com:443".into())));
            keys().remove("weather").unwrap();
        }
        s.close().await;
    })
    .await;
}

/// 环境变量是整个进程的，所以放在一个测试里先后做。
#[tokio::test]
async fn makes_an_app() {
    programs();
    std::env::set_var("XIDE_KEY_GROUP", "x-test-ide-loop");
    home("setup");
    use_setup().await;
    home("claude");
    talk_through(Kind::Anthropic).await;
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

    home("abilities");
    use_abilities().await;
    home("computer");
    use_computer().await;
    home("album");
    make_album().await;

    // 这一段最后做：扮演应用以后，工具就换成应用自己带的那一份了。
    home("openai");
    talk_through(Kind::OpenAi).await;
    improve(Kind::OpenAi).await;
    std::env::set_var("XIDE_HOME", PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("album"));
    use_album().await;
}
