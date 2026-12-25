//! OS1 第二批（有界字节缓冲 IO8–IO18）、OS1 129 出站撤权（OS1N1, OS1N4, OS1N5）与 OS0-135 离线核对测试。
#![cfg(target_arch = "x86_64")]

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use x_runtime::Runtime;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_os1buf_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn workspace_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn x_bin() -> PathBuf {
    let file = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let p = workspace_root().join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 x: {:?}", p);
    p
}

#[test]
fn os1_buffer_io8_to_io18() {
    let dir = temp_dir("buf");
    fs::write(dir.join("x.pack"), "pack os1buf @1.0.0\n").unwrap();
    fs::write(
        dir.join("buf_test.x"),
        r#"use std.io

test "IO8-IO16: buffer capacity, short/all write, wraparound, read_until, read_line, invalid state" {
    // IO8: 零和负容量报 invalid_capacity；最大 I64 可创建空队列不预分配；反复写 1 字节再读空存储不增长
    expect io.buffer(0) == err(io.BufferErr.invalid_capacity)
    expect io.buffer(-5) == err(io.BufferErr.invalid_capacity)
    const max_i64: I64 = 9_223_372_036_854_775_807
    var huge = io.buffer(max_i64)?
    expect huge.write("ok".bytes()) == ok(2)
    expect huge.read(max_i64) == ok(some("ok".bytes()))
    for i in 0..50 {
        expect huge.write("x".bytes()) == ok(1)
        expect huge.read(1) == ok(some("x".bytes()))
    }
    expect huge.storage.len() <= 2

    // IO9 & IO10: 空读 would_block、读 0 成功、负长度 invalid_length、短写与 write_all
    var b = io.buffer(4)?
    expect b.read(1) == err(io.BufferErr.would_block)
    expect b.read(0) == ok(some(Bytes.of([])))
    expect b.read(-1) == err(io.BufferErr.invalid_length)
    expect b.write_all("12345".bytes()) == err(io.BufferErr.too_large)
    expect b.write("ab12".bytes()) == ok(4)
    expect b.write("z".bytes()) == err(io.BufferErr.would_block)
    expect b.write(Bytes.of([])) == ok(0)
    expect b.write_all("z".bytes()) == err(io.BufferErr.would_block)

    // IO12: 环形回绕、复制独立、覆盖后先前返回值不变
    const first3 = b.read_exact(3)?
    expect first3 == "ab1".bytes()
    expect b.write("345".bytes()) == ok(3)
    var b_copy = b
    expect b.read_exact(4) == ok("2345".bytes())
    expect first3 == "ab1".bytes()
    expect b_copy.read_exact(4) == ok("2345".bytes())

    // IO11: read_exact 超容量 / would_block / unexpected_eof 后位置不变
    var bx = io.buffer(4)?
    expect bx.read_exact(5) == err(io.BufferErr.too_large)
    expect bx.write("hi".bytes()) == ok(2)
    expect bx.read_exact(3) == err(io.BufferErr.would_block)
    bx.finish()
    bx.finish()
    expect bx.write(Bytes.of([])) == err(io.BufferErr.closed)
    expect bx.write_all(Bytes.of([])) == err(io.BufferErr.closed)
    expect bx.read_exact(3) == err(io.BufferErr.unexpected_eof(needed: 3, available: 2))
    expect bx.read(2) == ok(some("hi".bytes()))
    expect bx.read(1) == ok(none)
    expect bx.read_until(10) == ok(none)
    expect bx.read_line() == ok(none)

    // IO13: read_until 保留 00/ff、换分隔符不漏旧数据、结束时交付尾段一次
    var bd = io.buffer(8)?
    expect bd.write(Bytes.of([0, 255, 1, 2, 0])) == ok(5)
    expect bd.read_until(99) == err(io.BufferErr.would_block)
    expect bd.read_until(1) == ok(some(Bytes.of([0, 255, 1])))
    bd.finish()
    expect bd.read_until(99) == ok(some(Bytes.of([2, 0])))
    expect bd.read_until(99) == ok(none)

    // IO14: 跨块 UTF-8 "中"(e4 b8 ad) 与拆分 CR/LF、连续换行产生空行、末尾 LF 不多出空行
    var bl = io.buffer(16)?
    const zhong = "中".bytes()
    expect bl.write(zhong.slice(start: 0, end: 1)) == ok(1)
    expect bl.read_line() == err(io.BufferErr.would_block)
    expect bl.write(zhong.slice(start: 1, end: 2)) == ok(1)
    expect bl.write(zhong.slice(start: 2, end: 3)) == ok(1)
    expect bl.write("\r".bytes()) == ok(1)
    expect bl.read_line() == err(io.BufferErr.would_block)
    expect bl.write("\n\nend\r".bytes()) == ok(6)
    bl.finish()
    expect bl.read_line() == ok(some("中"))
    expect bl.read_line() == ok(some(""))
    expect bl.read_line() == ok(some("end\r"))
    expect bl.read_line() == ok(none)

    // IO15: ff0a 报 invalid_utf8 且原字节保留可由 read_until(10) 取回；满而无分隔符报 too_large
    var bu = io.buffer(4)?
    expect bu.write(Bytes.of([255, 10])) == ok(2)
    expect bu.read_line() == err(io.BufferErr.invalid_utf8)
    expect bu.read_until(10) == ok(some(Bytes.of([255, 10])))
    expect bu.write("abcd".bytes()) == ok(4)
    expect bu.read_line() == err(io.BufferErr.too_large)
    bu.finish()
    expect bu.read_line() == ok(some("abcd"))

    // IO16: 手工构造非法状态报 invalid_state
    var broken = io.Buffer {
        capacity: 4, storage: [], head: 0, size: 2,
        finished: false, delimiter: 0, scanned: 0,
    }
    expect broken.read(1) == err(io.BufferErr.invalid_state)
    expect broken.write("a".bytes()) == err(io.BufferErr.invalid_state)
}
"#,
    )
    .unwrap();

    let rt = Command::new(x_bin())
        .args(["test", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "IO8-IO16 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // IO12 负例：对 const Buffer 调用可变方法报 X0711
    let bad_dir = temp_dir("buf_x0711");
    let bad_f = bad_dir.join("const_buf.x");
    fs::write(
        &bad_f,
        "use std.io\nfn f() -> Result[I64, io.BufferErr] {\n    const b = io.buffer(4)?\n    return b.write(\"a\".bytes())\n}\n",
    )
    .unwrap();
    let rb = Command::new(x_bin()).args(["check", bad_f.to_str().unwrap()]).output().unwrap();
    let ob = format!("{}{}", String::from_utf8_lossy(&rb.stdout), String::from_utf8_lossy(&rb.stderr));
    assert!(ob.contains("X0711"), "IO12 对常量 Buffer 调可变方法应报 X0711:\n{ob}");

    // IO17: spec/examples/byte_stream.x packet 测试
    let example = workspace_root().join("spec").join("examples").join("byte_stream.x");
    let r_pkt = Command::new(x_bin())
        .args([
            "run",
            example.to_str().unwrap(),
            "--json",
            "packet",
            r#"chunks=["ff","80e4b8","ad00ff00"]"#,
        ])
        .output()
        .unwrap();
    assert_eq!(
        r_pkt.status.code(),
        Some(0),
        "IO17 byte_stream packet 运行失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_pkt.stdout),
        String::from_utf8_lossy(&r_pkt.stderr)
    );
    let v: Value = serde_json::from_str(String::from_utf8_lossy(&r_pkt.stdout).trim()).unwrap();
    assert_eq!(
        v,
        json!({"ok": {"kind": "ff80", "topic": "中", "body": "ff00"}}),
        "IO17 packet 结果不符: {v}"
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad_dir);
}

#[test]
fn os1_129_outbound_revoke_per_runtime_and_permanent() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = Arc::clone(&hits);
    let srv = thread::spawn(move || {
        // 接受 2 次合法请求（A 撤销前 1 次 + B 在 A 撤销后 1 次）
        for _ in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            hits_srv.fetch_add(1, Ordering::SeqCst);
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            let _ = s.flush();
        }
    });

    let dir = temp_dir("rev129");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        format!("pack rev129 @1.0.0\nallow net \"127.0.0.1:{port}\"\n"),
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net

/// 出站撤权测试线。
strand Fetcher @1 {
    need http: net.Http@1

    /// 发一次 GET 并返回状态类别。
    tool fetch(url: String) -> String {
        return match http.read(net.Request.get(url)) {
            ok(resp) => "ok:\{resp.status}"
            err(net.NetErr.denied(_)) => "denied"
            err(net.NetErr.closed) => "closed"
            err(_) => "other"
        }
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let rb = Command::new(x_bin())
        .args(["build", pkg.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(rb.status.code(), Some(0));
    let xs = out.join("rev129.Fetcher.xs");

    let addr = format!("127.0.0.1:{port}");
    let url_json = format!(r#"{{"url":"http://127.0.0.1:{port}/ping"}}"#);

    let mut rt_a = Runtime::new().unwrap();
    let mut rt_b = Runtime::new().unwrap();
    rt_a.allow_net(&addr).unwrap();
    rt_b.allow_net(&addr).unwrap();

    let id_a = rt_a.weave(&xs).unwrap();
    let id_b = rt_b.weave(&xs).unwrap();

    // OS1N4: 未撤销前 wait_net_revoked(ZERO) 为 false
    assert!(!rt_a.wait_net_revoked(Duration::ZERO));
    assert!(!rt_b.wait_net_revoked(Duration::ZERO));

    // 撤销前 A 正常请求（hits -> 1）
    {
        let tools_a = x_agent::Tools::bind(&rt_a, id_a).unwrap();
        match tools_a.call("fetch", &url_json, None).unwrap() {
            x_agent::Response::Value(v) => assert_eq!(v, json!("ok:200")),
            _ => panic!("unexpected draft"),
        }
    }

    // OS1N1: 多线程并发只撤销 A，不影响 B
    thread::scope(|s| {
        for _ in 0..4 {
            let ra = &rt_a;
            s.spawn(move || ra.revoke_net());
        }
    });
    assert!(rt_a.wait_net_revoked(Duration::from_secs(5)), "OS1N4 A 排空应返回 true");
    assert!(rt_a.wait_net_revoked(Duration::ZERO), "OS1N4 A 零时限复核应返回 true");
    assert!(!rt_b.wait_net_revoked(Duration::ZERO), "OS1N1 B 不应受 A 撤权影响");

    // OS1N5: 撤销后对 A 再调用 allow_net 不能恢复，A 的新请求直接 denied 且服务器不收到请求
    let _ = rt_a.allow_net(&addr);
    {
        let tools_a = x_agent::Tools::bind(&rt_a, id_a).unwrap();
        match tools_a.call("fetch", &url_json, None).unwrap() {
            x_agent::Response::Value(v) => assert_eq!(v, json!("denied"), "OS1N5 撤权后 A 应始终 denied"),
            _ => panic!("unexpected draft"),
        }
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1, "OS1N5 撤权后对端不得收到 A 的新请求");

    // OS1N1: B 仍正常请求（hits -> 2）
    {
        let tools_b = x_agent::Tools::bind(&rt_b, id_b).unwrap();
        match tools_b.call("fetch", &url_json, None).unwrap() {
            x_agent::Response::Value(v) => assert_eq!(v, json!("ok:200"), "OS1N1 B 应照常可用"),
            _ => panic!("unexpected draft"),
        }
    }
    assert_eq!(hits.load(Ordering::SeqCst), 2);

    rt_a.unweave_all();
    rt_b.unweave_all();
    srv.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}
