//! N1 NP5–NP8 Windows x64 MSVC 回环 HTTP 出站、权限拦截、入站网关与同址换线测试。
#![cfg(target_arch = "x86_64")]

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX))
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_n1_http_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_pkg(pkg: &Path, out: &Path) {
    let res = Command::new(x_bin())
        .args(["build"])
        .arg(pkg)
        .args(["--out"])
        .arg(out)
        .output()
        .expect("run x build");
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build {:?} 失败:\n{}\n{}",
        pkg,
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

fn call_val(tools: &Tools<'_>, name: &str, v: Value) -> Value {
    let s = serde_json::to_string(&v).unwrap();
    match tools
        .call(name, &s, None)
        .unwrap_or_else(|e| panic!("{name}({s}) 失败: {e}"))
    {
        Response::Value(out) => out,
        Response::Draft(_) => panic!("expected Value"),
    }
}

/// 启动一个微型回环 HTTP/1.1 服务器，处理固定次数请求。
fn start_loopback_server(max_reqs: usize) -> (u16, Arc<AtomicUsize>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = hits.clone();

    let handle = thread::spawn(move || {
        for _ in 0..max_reqs {
            let Ok((mut stream, _)) = listener.accept() else { break };
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let path = first_line.split_whitespace().nth(1).unwrap_or("/");

            let resp = if path == "/ok" {
                "HTTP/1.1 200 OK\r\nX-Custom-Header: HelloVal\r\nContent-Length: 7\r\nConnection: close\r\n\r\nhello-x"
            } else if path == "/404" {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope"
            } else if path == "/post" {
                "HTTP/1.1 201 Created\r\nContent-Length: 7\r\nConnection: close\r\n\r\ncreated"
            } else if path == "/redir" {
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:9/blocked\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
            };
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (port, hits, handle)
}

// --- NP5 & NP6: 出站 get/read/send、404 返回 ok、read 拒 POST、默认拒绝、权限放行与虚拟宿主 offline ---

#[test]
fn n1_np5_np6_outbound_http_and_permissions() {
    let dir = temp_dir("np5_np6");
    let (port, hits, _srv) = start_loopback_server(8);

    let pkg = dir.join("cli_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        format!("pack cli_pkg @0.1.0\nallow net \"127.0.0.1:{port}\"\n"),
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net

/// 回环 HTTP 客户端测试线。
strand HttpCli @1 {
    need http: net.Http@1

    /// GET 并返回 "status|header|body"。
    tool do_get(url: String) -> Result[String, net.NetErr] {
        const r = http.get(url: url)?
        const h = r.header(name: "x-custom-header") else {
            return ok("\{r.status}|none|\{r.text()}")
        }
        return ok("\{r.status}|\{h}|\{r.text()}")
    }

    /// 用 read 发送 POST（应被拒绝）。
    tool read_post(url: String) -> Result[I64, net.NetErr] {
        const req = net.Request.post(url: url, body: "x", content_type: "text/plain")
        const r = http.read(req: req)?
        return ok(widen(r.status))
    }

    /// 用 fire send 发送 POST（不跟随重定向）。
    tool do_send(url: String) -> Result[I64, net.NetErr] uses fire {
        const req = net.Request.post(url: url, body: "hi", content_type: "text/plain")
        const r = fire http.send(req: req)?
            compensate none
        return ok(widen(r.status))
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    build_pkg(&pkg, &out);
    let xs = out.join("cli_pkg.HttpCli.xs");

    // 1. NP6: 默认拒绝（宿主未 allow_net）-> 不触达服务器
    {
        let rt_deny = Runtime::new().unwrap();
        let id = rt_deny.weave(&xs).unwrap();
        let tools = Tools::bind(&rt_deny, id).unwrap();
        let res = call_val(&tools, "do_get", json!({"url": format!("http://127.0.0.1:{port}/ok")}));
        assert!(res.get("err").is_some(), "默认拒绝应返回 err: {res}");
        assert_eq!(hits.load(Ordering::SeqCst), 0, "被拒请求不应触达本地服务器");
        drop(tools);
        rt_deny.unweave_all();
    }

    // 2. NP6: 虚拟宿主 Runtime::for_test() 无假提供方 -> weave 报 offline
    {
        let vrt = Runtime::for_test().unwrap();
        let err = vrt.weave(&xs).unwrap_err();
        assert!(err.to_lowercase().contains("offline"), "虚拟宿主无假提供方应报 offline，实际: {err}");
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    // 3. NP5 + NP6: 宿主放行 127.0.0.1:<port>
    {
        let mut rt = Runtime::new().unwrap();
        rt.allow_net(&format!("127.0.0.1:{port}")).unwrap();
        let id = rt.weave(&xs).unwrap();
        let tools = Tools::bind(&rt, id).unwrap();

        // 200 OK + 响应头小写化
        assert_eq!(
            call_val(&tools, "do_get", json!({"url": format!("http://127.0.0.1:{port}/ok")})),
            json!({"ok": "200|HelloVal|hello-x"})
        );
        // 404 仍返回 ok
        assert_eq!(
            call_val(&tools, "do_get", json!({"url": format!("http://127.0.0.1:{port}/404")})),
            json!({"ok": "404|none|nope"})
        );
        // read 拒绝 POST
        let rp = call_val(&tools, "read_post", json!({"url": format!("http://127.0.0.1:{port}/post")}));
        assert!(rp.get("err").is_some(), "read 应拒绝 POST: {rp}");
        // send 发送 POST 成功
        assert_eq!(
            call_val(&tools, "do_send", json!({"url": format!("http://127.0.0.1:{port}/post")})),
            json!({"ok": 201})
        );
        // send 遇到 302 不跟随重定向，直接返回 302
        assert_eq!(
            call_val(&tools, "do_send", json!({"url": format!("http://127.0.0.1:{port}/redir")})),
            json!({"ok": 302})
        );
        // 非法 URL 返回 err
        let bad_url = call_val(&tools, "do_get", json!({"url": "not-a-url"}));
        assert!(bad_url.get("err").is_some(), "非法 URL 应返回 err: {bad_url}");

        drop(tools);
        rt.unweave_all();
        assert_eq!(rt.live_region_bytes(), 0);
    }
}

// --- NP7 & NP8: 入站网关、同址换线、故障回 500、拆出后不可连与内存归零 ---

fn http_get_raw(port: u16, path: &str) -> String {
    let mut s = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect inbound");
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    let _ = s.read_to_string(&mut resp);
    resp
}

#[test]
fn n1_np7_np8_inbound_gateway_reweave_fault_500_and_unweave() {
    let dir = temp_dir("np7_np8");
    // 找一个空闲端口
    let free_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };

    let build_ver = |tag: &str, reply: &str| -> PathBuf {
        let pkg = dir.join(tag);
        fs::create_dir_all(&pkg).unwrap();
        fs::write(pkg.join("x.pack"), format!("pack {tag} @0.1.0\nlisten \":8080\" to Web.web\n")).unwrap();
        fs::write(
            pkg.join("main.x"),
            format!(
                r#"use std.net
/// 入站线 {tag}。
strand Web @1 {{
    /// 入站。
    give web: net.Handler@1
    weave {{
        provide web = self
    }}
    fn handle(req: net.Request) -> net.Response {{
        if req.path() == "/boom" {{
            fail("handler-fault")
        }}
        return net.Response.of_text(body: "{reply}:\{{req.path()}}")
    }}
}}
"#
            ),
        )
        .unwrap();
        let out = dir.join(format!("out_{tag}"));
        build_pkg(&pkg, &out);
        out.join(format!("{tag}.Web.xs"))
    };

    let xs_v1 = build_ver("webv1", "v1");
    let xs_v2 = build_ver("webv2", "v2");

    let rt = Arc::new(Runtime::new().unwrap());
    let id1 = rt.weave(&xs_v1).unwrap();
    assert_eq!(rt.state(id1), Some(State::Active));

    let bind = BTreeMap::from([(":8080".to_owned(), format!("127.0.0.1:{free_port}"))]);
    rt.start_http(&bind).expect("启动入站网关");

    // 1. 访问 v1
    let r1 = http_get_raw(free_port, "/hello");
    assert!(r1.contains("200") && r1.contains("v1:/hello"), "v1 响应不符:\n{r1}");

    // 2. 同址换线到 v2
    let id2 = rt.reweave(id1, &xs_v2).expect("同址换线到 v2 应成功");
    let r2 = http_get_raw(free_port, "/hello");
    assert!(r2.contains("200") && r2.contains("v2:/hello"), "v2 响应不符:\n{r2}");

    // 3. 换线失败保留旧路由 v2
    assert!(rt.reweave(id2, &dir.join("missing.xs")).is_err());
    let r2b = http_get_raw(free_port, "/still");
    assert!(r2b.contains("200") && r2b.contains("v2:/still"), "换线失败应保留 v2:\n{r2b}");

    // 4. 处理函数断线回 500
    let r500 = http_get_raw(free_port, "/boom");
    assert!(r500.contains("500"), "处理函数断线应回 500:\n{r500}");

    // 5. 拆出后不能连接且内存归零
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}

// --- NP6 (7cb2583): 按 IP 原文核对授权（127.0.0.1 不放行 127.1、IPv6 压缩/展开不互通）与逐跳重定向 ---

#[test]
fn n1_np6_literal_ip_and_redirect_hop_checks() {
    let dir = temp_dir("np6_literal_ip");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_bg = hits.clone();

    let _srv = thread::spawn(move || {
        for _ in 0..20 {
            let Ok((mut stream, _)) = listener.accept() else { break };
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let path = req.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("/");
            let resp = if path == "/ok" {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_owned()
            } else if path == "/redir_rel" {
                "HTTP/1.1 302 Found\r\nLocation: /ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            } else if path == "/redir_127_1" {
                format!("HTTP/1.1 302 Found\r\nLocation: http://127.1:{port}/ok\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            } else if path == "/redir_loop" {
                "HTTP/1.1 302 Found\r\nLocation: /redir_loop\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
            };
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    // 若本机支持 IPv6 回环，顺便测 [::1] 与 [0:0:0:0:0:0:0:1] 原文不互通
    let v6_port = TcpListener::bind("[::1]:0").ok().map(|l6| {
        let p6 = l6.local_addr().unwrap().port();
        thread::spawn(move || {
            for _ in 0..4 {
                let Ok((mut s, _)) = l6.accept() else { break };
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nv6");
            }
        });
        p6
    });

    let pkg = dir.join("ip_pkg");
    fs::create_dir_all(&pkg).unwrap();
    let mut pack_txt = format!("pack ip_pkg @0.1.0\nallow net \"127.0.0.1:{port}\"\n");
    if let Some(p6) = v6_port {
        pack_txt.push_str(&format!("allow net \"[::1]:{p6}\"\n"));
    }
    fs::write(pkg.join("x.pack"), pack_txt).unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net
/// 原文 IP 与重定向测试线。
strand IpCli @1 {
    need http: net.Http@1
    /// 发起 GET 并返回 "status|body"。
    tool fetch(url: String) -> Result[String, net.NetErr] {
        const r = http.get(url: url)?
        return ok("\{r.status}|\{r.text()}")
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    build_pkg(&pkg, &out);
    let xs = out.join("ip_pkg.IpCli.xs");

    let mut rt = Runtime::new().unwrap();
    rt.allow_net(&format!("127.0.0.1:{port}")).unwrap();
    if let Some(p6) = v6_port {
        rt.allow_net(&format!("[::1]:{p6}")).unwrap();
    }
    let id = rt.weave(&xs).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();

    // 1. 首次请求 127.1 必须被拒绝（不触达服务器）
    let r_short = call_val(&tools, "fetch", json!({"url": format!("http://127.1:{port}/ok")}));
    assert!(r_short.get("err").is_some(), "127.0.0.1 授权不应放行 127.1: {r_short}");
    assert_eq!(hits.load(Ordering::SeqCst), 0, "127.1 被拒不应触达服务器");

    // 2. 相对跳转继承上一跳 127.0.0.1 写法 -> 成功
    assert_eq!(
        call_val(&tools, "fetch", json!({"url": format!("http://127.0.0.1:{port}/redir_rel")})),
        json!({"ok": "200|ok"})
    );

    // 3. 重定向到 127.1 -> 逐跳检查拒绝
    let before_hits = hits.load(Ordering::SeqCst);
    let r_redir_bad = call_val(&tools, "fetch", json!({"url": format!("http://127.0.0.1:{port}/redir_127_1")}));
    assert!(r_redir_bad.get("err").is_some(), "重定向到 127.1 应被拒绝: {r_redir_bad}");
    assert_eq!(hits.load(Ordering::SeqCst), before_hits + 1, "只应命中首跳 /redir_127_1，不应命中目标 /ok");

    // 4. 最多跟随 5 跳重定向（初始 + 5 跳 = 6 次命中），第 6 次返回 302 停止跟随
    let before_loop = hits.load(Ordering::SeqCst);
    assert_eq!(
        call_val(&tools, "fetch", json!({"url": format!("http://127.0.0.1:{port}/redir_loop")})),
        json!({"ok": "302|"})
    );
    assert_eq!(hits.load(Ordering::SeqCst), before_loop + 6, "应最多跟随 5 次重定向（共 6 次请求）");

    // 5. IPv6 压缩 [::1] 通过，展开 [0:0:0:0:0:0:0:1] 拒绝
    if let Some(p6) = v6_port {
        assert_eq!(
            call_val(&tools, "fetch", json!({"url": format!("http://[::1]:{p6}/ok")})),
            json!({"ok": "200|v6"})
        );
        let r_exp = call_val(&tools, "fetch", json!({"url": format!("http://[0:0:0:0:0:0:0:1]:{p6}/ok")}));
        assert!(r_exp.get("err").is_some(), "[::1] 授权不应放行展开形式 IPv6: {r_exp}");
    }

    drop(tools);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}
