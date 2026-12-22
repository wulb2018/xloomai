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
    net::TcpListener,
    sync::mpsc,
};
use xide::{
    agent::{serve, Talk},
    apps::shelf,
    payload::Package,
    screen::{hidden, Pages, Which},
    settings::{Kind, Service, Settings},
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
            let (mut asked, mut said, mut press) = (Vec::new(), String::new(), press.iter());
            loop {
                let e = tokio::time::timeout(Duration::from_secs(60), s.heard.recv()).await;
                match e.expect("没有动静了").unwrap() {
                    Event::Say(text) if text == "好了。" => break,
                    Event::Say(text) if text.contains("没有做完") => panic!("{text}"),
                    Event::Say(text) => said = text,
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
                            s.to.send(Command::Answer(*id, n)).unwrap();
                        }
                    }
                    _ => {}
                }
            }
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
            let body: Value = serde_json::from_slice(&body).unwrap();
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

    async fn close(self) {
        drop(self.to);
        self.worker.await.unwrap();
    }
}

fn model_is(kind: Kind, url: String) {
    let service = Service { kind, url, model: "m".into(), key: None, effort: None };
    Settings { model: Some(service), voice: None }.save().unwrap();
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
    std::fs::copy(env!("CARGO_BIN_EXE_xideset"), to.join("xideset.exe")).unwrap();
    std::env::set_var("XIDE_BIN", to);
    std::env::set_var("XIDE_HIDDEN", "1");
}

/// 环境变量是整个进程的，所以放在一个测试里先后做。
#[tokio::test]
async fn makes_an_app() {
    programs();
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

    // 这一段最后做：扮演应用以后，工具就换成应用自己带的那一份了。
    home("openai");
    talk_through(Kind::OpenAi).await;
    improve(Kind::OpenAi).await;
}
