//! 用假的服务测，两种连接方式、两代协议。不连真的外部服务。

mod fake;

use std::{
    io::{ErrorKind, Read},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};

use fake::{Http, ARGS};
use serde_json::{json, Value};
use x_mcp::{Config, Content, How, Server};

const LIMIT: Duration = Duration::from_secs(20);

/// 不是测试：别的测试把这个程序再启动一次，让它当服务。
#[test]
fn fake_server() {
    if let Ok(kind) = std::env::var("FAKE_MCP") {
        if kind == "host" {
            let port = std::env::var("FAKE_PORT").unwrap();
            let _s = start(&program("stubborn", &[("FAKE_PORT", &port)]));
            thread::sleep(Duration::from_secs(60));
        }
        fake::stdio(&kind);
        std::process::exit(0);
    }
}

fn program(kind: &str, env: &[(&str, &str)]) -> Config {
    let mut all = vec![("FAKE_MCP".to_string(), kind.to_string())];
    all.extend(env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let command = std::env::current_exe().unwrap().to_str().unwrap().into();
    let args = ARGS.iter().map(|s| s.to_string()).collect();
    Config {
        name: "假的".into(),
        how: How::Stdio {
            command,
            args,
            env: all,
        },
    }
}

fn site(url: String) -> Config {
    let headers = vec![
        ("Authorization".into(), "Bearer 1".into()),
        ("accept".into(), "x".into()),
    ];
    Config {
        name: "假的".into(),
        how: How::Http { url, headers },
    }
}

fn start(config: &Config) -> Server {
    Server::start(config, LIMIT).unwrap()
}

fn text(s: &Server, tool: &str, args: Value) -> String {
    match s.call(tool, args, LIMIT).unwrap().as_slice() {
        [Content::Text(text)] => text.clone(),
        other => panic!("{other:?}"),
    }
}

fn names(s: &Server) -> Vec<String> {
    s.tools().into_iter().map(|t| t.name).collect()
}

/// 等到成立为止。
fn soon(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {what}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

/// 两种连接方式、两代协议都要做到的。
fn everything(s: &Server) {
    assert_eq!(
        names(s),
        [
            "echo",
            "picture",
            "fail",
            "sleep",
            "grow",
            "ask",
            "env",
            "cancelled",
            "die"
        ]
    );
    let echo = &s.tools()[0];
    assert_eq!(echo.description, "原样返回");
    assert_eq!(echo.input_schema["properties"]["text"]["type"], "string");
    assert_eq!(
        text(s, "echo", json!({"text": "你好\n第二行"})),
        "你好\n第二行"
    );
    assert_eq!(
        text(s, "echo", json!({"text": "x".repeat(3000)})).len(),
        3000
    );
    assert_eq!(
        s.call("picture", Value::Null, LIMIT),
        Ok(vec![Content::Picture(vec![0x89, b'P', b'N', b'G'])])
    );
    assert_eq!(s.call("fail", json!({}), LIMIT), Err("磁盘满了".into()));
    assert!(s
        .call("nope", json!({}), LIMIT)
        .unwrap_err()
        .contains("Unknown tool"));
    assert!(s
        .call("echo", json!([1]), LIMIT)
        .unwrap_err()
        .contains("must be an object"));
    // 几个线程同时用，慢的不挡快的，回答不会给错人。
    let begin = Instant::now();
    thread::scope(|scope| {
        for n in 0..8 {
            let ms = (600 - n * 50).to_string();
            scope.spawn(move || {
                assert_eq!(
                    text(s, "sleep", json!({"ms": ms.parse::<u64>().unwrap()})),
                    ms
                )
            });
        }
    });
    assert!(
        begin.elapsed() < Duration::from_secs(3),
        "{:?}",
        begin.elapsed()
    );
    // 到时间就不等了，之后照常能用。
    let begin = Instant::now();
    let late = s
        .call("sleep", json!({"ms": 3000}), Duration::from_millis(300))
        .unwrap_err();
    assert!(late.contains("gave no result"), "{late}");
    assert!(
        begin.elapsed() < Duration::from_secs(2),
        "{:?}",
        begin.elapsed()
    );
    assert_eq!(text(s, "echo", json!({"text": "还能用"})), "还能用");
    // 工具变了会自己更新。
    assert_eq!(text(s, "grow", json!({})), "长大了");
    soon("新工具", || names(s).contains(&"grown".to_string()));
    assert!(s.is_running());
}

#[test]
fn an_old_program() {
    let s = start(&program("old", &[("MY_TOKEN", "t-1")]));
    everything(&s);
    assert_eq!(text(&s, "ask", json!({})), "{} -32601");
    soon("取消的通知", || {
        text(&s, "cancelled", json!({})).len() > 2
    });
    let big = "长".repeat(2_000_000);
    assert_eq!(text(&s, "echo", json!({"text": big})), big);
    // 只给它需要的环境变量，cargo 设的这些它看不到。
    let env = text(&s, "env", json!({}));
    assert!(
        env.contains("MY_TOKEN=t-1") && !env.contains("CARGO_"),
        "{env}"
    );
    // 程序退出：在等的和之后的调用都马上得到原因。
    let begin = Instant::now();
    let why = s.call("die", json!({}), LIMIT).unwrap_err();
    assert!(
        why.contains("exited with code 3") && why.contains("配置文件坏了"),
        "{why}"
    );
    assert!(s
        .call("echo", json!({}), LIMIT)
        .unwrap_err()
        .contains("exited with code 3"));
    assert!(
        begin.elapsed() < Duration::from_secs(5),
        "{:?}",
        begin.elapsed()
    );
    assert!(!s.is_running());
}

#[test]
fn a_new_program() {
    everything(&start(&program("new", &[])));
}

#[test]
fn a_program_that_is_not_ready() {
    let begin = Instant::now();
    let why = Server::start(&program("silent", &[]), Duration::from_secs(1))
        .err()
        .unwrap();
    assert!(
        why.contains("`假的`") && why.contains("1 seconds") && why.contains("正在下载 12%"),
        "{why}"
    );
    assert!(
        begin.elapsed() < Duration::from_secs(4),
        "{:?}",
        begin.elapsed()
    );
}

/// 对方不读输入时，也按时返回。
#[test]
fn a_program_that_stops_reading() {
    let s = start(&program("old", &[]));
    let limit = Duration::from_millis(300);
    assert!(s.call("stall", json!({}), limit).is_err());
    let begin = Instant::now();
    assert!(s
        .call("echo", json!({"text": "x".repeat(3_000_000)}), limit)
        .unwrap_err()
        .contains("gave no result"));
    assert!(
        begin.elapsed() < Duration::from_secs(2),
        "{:?}",
        begin.elapsed()
    );
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("x-mcp-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_program_leaves_by_itself() {
    let dir = folder("bye");
    let file = dir.join("bye.txt");
    let s = start(&program("old", &[("FAKE_BYE", file.to_str().unwrap())]));
    let begin = Instant::now();
    drop(s);
    assert!(
        begin.elapsed() < Duration::from_millis(500),
        "{:?}",
        begin.elapsed()
    );
    soon("程序自己收尾", || {
        std::fs::read_to_string(&file).is_ok_and(|t| t == "再见")
    });
    std::fs::remove_dir_all(dir).unwrap();
}

/// 程序结束了，它的连接就断开。
fn gone(one: &mut TcpStream) {
    one.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
    let got = one.read(&mut [0; 1]);
    let timed_out = |k| matches!(k, ErrorKind::WouldBlock | ErrorKind::TimedOut);
    assert!(
        !matches!(&got, Err(e) if timed_out(e.kind())),
        "still there: {got:?}"
    );
}

/// 不肯走的程序，连同它启动的程序一起结束。
#[test]
fn a_program_that_will_not_leave() {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port().to_string();
    let s = start(&program("stubborn", &[("FAKE_PORT", &port)]));
    let mut both = [door.accept().unwrap().0, door.accept().unwrap().0];
    drop(s);
    both.iter_mut().for_each(gone);
}

/// 用这个库的程序被强行结束时，来不及收尾，服务也要跟着结束。
#[test]
fn the_host_is_killed() {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut host = std::process::Command::new(std::env::current_exe().unwrap())
        .args(ARGS)
        .env("FAKE_MCP", "host")
        .env("FAKE_PORT", door.local_addr().unwrap().port().to_string())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut both = [door.accept().unwrap().0, door.accept().unwrap().0];
    host.kill().unwrap();
    host.wait().unwrap();
    if cfg!(windows) {
        both.iter_mut().for_each(gone);
    } else {
        // Linux 上只保证服务自己。它启动的程序要看它自己收不收尾，这里的两个谁先连上不一定。
        thread::sleep(Duration::from_secs(1));
        let ended = both.iter().filter(|one| {
            one.set_nonblocking(true).unwrap();
            !matches!(one.peek(&mut [0; 1]), Err(e) if e.kind() == ErrorKind::WouldBlock)
        });
        assert!(ended.count() >= 1);
    }
}

/// `npx` 这样的命令是一个脚本，Windows 上还是 `.cmd`。名字里有空格和中文。
#[test]
fn a_script_found_in_path() {
    let dir = folder("脚本 a");
    let me = std::env::current_exe().unwrap();
    let me = me.to_str().unwrap();
    if cfg!(windows) {
        std::fs::write(dir.join("fake-mcp"), "#!/bin/sh\nexit 9\n").unwrap();
        std::fs::write(dir.join("fake-mcp.cmd"), format!("@\"{me}\" %*\r\n")).unwrap();
    } else {
        let file = dir.join("fake-mcp");
        std::fs::write(&file, format!("#!/bin/sh\n\"{me}\" \"$@\"\n")).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    }
    let old = std::env::var_os("PATH").unwrap();
    let path =
        std::env::join_paths(std::iter::once(dir.clone()).chain(std::env::split_paths(&old)))
            .unwrap();
    let mut config = program("old", &[("PATH", path.to_str().unwrap())]);
    if let How::Stdio { command, .. } = &mut config.how {
        *command = "fake-mcp".into();
    }
    let s = start(&config);
    assert_eq!(text(&s, "echo", json!({"text": "脚本"})), "脚本");
    drop(s);
    thread::sleep(Duration::from_millis(500));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_program_that_is_not_installed() {
    let how = |command: &str, args: &[&str]| Config {
        name: "没装".into(),
        how: How::Stdio {
            command: command.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            env: vec![],
        },
    };
    let why = Server::start(&how("no-such-program-x", &[]), LIMIT)
        .err()
        .unwrap();
    assert!(
        why.contains("program `no-such-program-x` not found"),
        "{why}"
    );
    if cfg!(windows) {
        // 命令行自己的提示是系统的编码，不能变成乱码。
        let why = Server::start(&how("cmd", &["/c", "no-such-program-x"]), LIMIT)
            .err()
            .unwrap();
        assert!(
            why.contains("no-such-program-x") && !why.contains('\u{fffd}'),
            "{why}"
        );
    }
}

#[test]
fn an_old_site() {
    let http = Http::start(false);
    let s = start(&site(http.url("/mcp?key=1")));
    everything(&s);
    assert_eq!(text(&s, "ask", json!({})), "{} -32601");
    // 服务先断开，过一会儿接着给结果。
    assert_eq!(text(&s, "later", json!({})), "接上了");
    soon("取消的通知", || {
        !http.brain.cancelled.lock().unwrap().is_empty()
    });
    assert_eq!(
        http.count(|g| g.headers["authorization"] != "Bearer 1" || g.path != "/mcp?key=1"),
        0
    );
    // 会话过期：自动重新打招呼，几个线程同时遇到也只打一次。
    http.session.fetch_add(1, Ordering::SeqCst);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(text(&s, "echo", json!({"text": "又好了"})), "又好了"));
        }
    });
    assert_eq!(http.count(|g| g.body["method"] == "initialize"), 2);
    // 停掉：长连接关上，会话也告诉服务不用了。
    let begin = Instant::now();
    drop(s);
    assert!(
        begin.elapsed() < Duration::from_millis(500),
        "{:?}",
        begin.elapsed()
    );
    soon("DELETE", || {
        http.count(|g| g.method == "DELETE" && g.headers["mcp-session-id"] == "s2") == 1
    });
}

#[test]
fn a_new_site() {
    let http = Http::start(true);
    let s = start(&site(http.url("/moved")));
    everything(&s);
    drop(s);
    assert_eq!(http.count(|g| g.method != "POST"), 0);
    // 停掉以后，听通知的连接也断开了。
    let mut ear = http.ears.lock().unwrap().remove(0);
    gone(&mut ear);
}

/// 停掉时，别的线程正在等的调用马上返回，之后的调用也是。
#[test]
fn stopping_ends_the_calls() {
    let (old, new) = (Http::start(false), Http::start(true));
    for config in [
        program("old", &[]),
        site(old.url("/mcp")),
        site(new.url("/mcp")),
    ] {
        let s = start(&config);
        thread::scope(|scope| {
            let call =
                scope.spawn(|| (s.call("sleep", json!({"ms": 5000}), LIMIT), Instant::now()));
            thread::sleep(Duration::from_millis(300));
            let begin = Instant::now();
            s.stop();
            let (got, end) = call.join().unwrap();
            assert!(got.unwrap_err().contains("already stopped"));
            assert!(
                end - begin < Duration::from_millis(500),
                "{:?}",
                end - begin
            );
        });
        assert!(!s.is_running());
        assert!(s
            .call("echo", json!({"text": "a"}), LIMIT)
            .unwrap_err()
            .contains("already stopped"));
    }
}

#[test]
fn sites_that_do_not_work() {
    let http = Http::start(false);
    let why = |url: String, limit| {
        Server::start(&site(url), Duration::from_secs(limit))
            .err()
            .unwrap()
    };
    for (path, part) in [
        ("/login", "put the key in headers"),
        ("/login", "no key"),
        ("/page", "no MCP server at this URL (404)"),
        ("/web", "cannot read the server"),
        ("/slow", "after 2 seconds"),
        ("/cut", "disconnected"),
        ("/away", "https://other.example.com/mcp;"),
    ] {
        let begin = Instant::now();
        let why = why(http.url(path), 2);
        assert!(
            why.contains(part) && !why.contains("Bearer"),
            "{path}\n{why}"
        );
        assert!(
            begin.elapsed() < Duration::from_secs(4),
            "{path} {:?}",
            begin.elapsed()
        );
    }
    let free = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // Windows 会重试两秒才说连不上。
    let why = why(format!("http://127.0.0.1:{free}/mcp"), 10);
    assert!(why.contains("cannot connect to 127.0.0.1"), "{why}");
}
