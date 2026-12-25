//! N3 宿主测试：net.Live（LV1–LV2, LV4–LV6, LV9–LV10, LV16）与 net.Socket（WS1–WS4, WS7, WS12, WS16）。
//! 全部使用本机 TcpListener 模拟服务器，不连接外网。

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_n3host_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn bin_path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let p = root.join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 {name}: {:?}", p);
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .expect("run x build");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

fn call_host_json(xs: &Path, allows: &[String], call: &str) -> Value {
    let mut cmd = Command::new(bin_path("xhost"));
    for a in allows {
        cmd.arg("--allow-net").arg(a);
    }
    let r = cmd
        .args([xs.to_str().unwrap(), "--call-json", call])
        .output()
        .expect("run xhost");
    assert_eq!(
        r.status.code(),
        Some(0),
        "xhost 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let raw = String::from_utf8_lossy(&r.stdout);
    let trimmed = raw.trim();
    let json_part = trimmed.split_once(" = ").map(|(_, v)| v).unwrap_or(trimmed);
    serde_json::from_str(json_part)
        .unwrap_or_else(|e| panic!("解析 xhost 输出失败 ({e}): {trimmed:?}"))
}

/// 最小 SHA-1 实现（仅用于 RFC 6455 Sec-WebSocket-Accept 握手计算）。
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let tmp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, &hi) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&hi.to_be_bytes());
    }
    out
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        let b1 = if i + 1 < data.len() { data[i + 1] } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] } else { 0 };
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < data.len() { T[(n & 63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}

fn write_ws_frame(stream: &mut std::net::TcpStream, fin: bool, opcode: u8, payload: &[u8]) {
    let b0 = (if fin { 0x80 } else { 0 }) | (opcode & 0x0F);
    let mut hdr = vec![b0];
    if payload.len() < 126 {
        hdr.push(payload.len() as u8);
    } else if payload.len() <= 65535 {
        hdr.push(126);
        hdr.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        hdr.push(127);
        hdr.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    stream.write_all(&hdr).unwrap();
    stream.write_all(payload).unwrap();
    stream.flush().unwrap();
}

fn read_ws_client_frame(stream: &mut std::net::TcpStream) -> (u8, Vec<u8>, bool) {
    let mut h = [0u8; 2];
    stream.read_exact(&mut h).unwrap();
    let opcode = h[0] & 0x0F;
    let masked = (h[1] & 0x80) != 0;
    let mut len = (h[1] & 0x7F) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).unwrap();
        len = u16::from_be_bytes(ext) as usize;
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).unwrap();
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).unwrap();
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    (opcode, payload, masked)
}

#[test]
fn n3_live_and_socket_host_end_to_end() {
    // 1. 本机 HTTP 流式服务器（处理 3 次请求：chunked、204、截断的 Content-Length）
    let http_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let http_port = http_listener.local_addr().unwrap().port();
    let http_srv = thread::spawn(move || {
        for _ in 0..3 {
            let (mut s, _) = http_listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.starts_with("GET /chunked ") {
                s.write_all(b"HTTP/1.1 200 OK\r\nX-Custom: HelloHdr\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
                s.flush().unwrap();
                s.write_all(b"6\r\n\xe4\xbd\xa0\xe5\xa5\xbd\r\n").unwrap();
                s.flush().unwrap();
                s.write_all(b"4\r\n-end\r\n0\r\n\r\n").unwrap();
                s.flush().unwrap();
            } else if req.starts_with("GET /empty ") {
                s.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap();
                s.flush().unwrap();
            } else if req.starts_with("GET /trunc ") {
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npart").unwrap();
                s.flush().unwrap();
                // 直接断开（不发完 100 字节）
            }
        }
    });

    // 2. 本机 WebSocket 服务器（处理 2 次请求：正常收发+分片+ping+1000 关闭，以及拒绝 200）
    let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ws_port = ws_listener.local_addr().unwrap().port();
    let ws_srv = thread::spawn(move || {
        for _ in 0..2 {
            let (mut s, _) = ws_listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.starts_with("GET /reject ") {
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nno").unwrap();
                s.flush().unwrap();
                continue;
            }
            let key = req
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("sec-websocket-key").then(|| v.trim().to_string())
                })
                .expect("Sec-WebSocket-Key");
            let accept_src = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
            let accept = base64_encode(&sha1(accept_src.as_bytes()));
            let resp = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            s.write_all(resp.as_bytes()).unwrap();
            s.flush().unwrap();

            // 读客户端发来的文字消息（校验 masked=true）
            let (op, payload, masked) = read_ws_client_frame(&mut s);
            assert_eq!(op, 1, "WS2 应收到文字帧");
            assert!(masked, "WS2 客户端帧必须掩码");
            assert_eq!(String::from_utf8(payload).unwrap(), "ping-from-x");

            // WS12: 发一个 ping，客户端宿主应自动回 pong 且应用不可见
            write_ws_frame(&mut s, true, 9, b"hb");
            // WS1: 分片发送带汉字的文字消息（在汉字中间切开）
            let msg_bytes = "回声OK".as_bytes();
            write_ws_frame(&mut s, false, 1, &msg_bytes[..2]);
            write_ws_frame(&mut s, true, 0, &msg_bytes[2..]);
            // WS3: 发 1000 正常关闭帧
            write_ws_frame(&mut s, true, 8, &1000u16.to_be_bytes());

            // 读回 pong（验证 WS12）
            let (pop, ppayload, pmasked) = read_ws_client_frame(&mut s);
            assert_eq!(pop, 10, "WS12 应自动回复 pong");
            assert!(pmasked);
            assert_eq!(ppayload, b"hb");
        }
    });

    // 3. 构建测试 X 包
    let dir = temp_dir("pkg");
    fs::write(
        dir.join("x.pack"),
        format!(
            "pack n3host @1.0.0\nallow net \"127.0.0.1:{http_port}\"\nallow net \"127.0.0.1:{ws_port}\"\n"
        ),
    )
    .unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.net
use std.text

/// N3 宿主测试线。
strand Client @1 {
    need live: net.Live@1
    need sock: net.Socket@1

    /// LV1/LV2/LV10: 读分块响应、大小写不敏感 header、close 后再读为 closed。
    tool read_chunked(url: String) -> Result[String, net.NetErr] {
        const opened = live.open(net.Request.get(url))?
        const hdr = opened.header("x-custom") else {
            return ok("no-hdr")
        }
        var parts: List[Bytes] = []
        while true {
            const c = live.next(opened.id)?
            match c {
                none => {
                    break
                }
                some(bs) => {
                    parts.push(bs)
                }
            }
        }
        // 收完后再要仍是 none
        const again = live.next(opened.id)?
        const again_ok = match again {
            none => true
            some(_) => false
        }
        live.close(opened.id)
        live.close(opened.id)
        const after_close = live.next(opened.id)
        const closed_ok = match after_close {
            err(net.NetErr.closed) => true
            _ => false
        }
        const body = text.decode(Bytes.join(parts)) else {
            return ok("bad-utf8")
        }
        return ok("\{opened.status}:\{hdr}:\{body}:\{again_ok}:\{closed_ok}")
    }

    /// LV1 204 无正文。
    tool read_empty(url: String) -> Result[Bool, net.NetErr] {
        const opened = live.open(net.Request.get(url))?
        const c = live.next(opened.id)?
        return match c {
            none => ok(opened.status == 204)
            some(_) => ok(false)
        }
    }

    /// LV4 截断 Content-Length：先拿到已发内容，随后 closed。
    tool read_trunc(url: String) -> Result[String, net.NetErr] {
        const opened = live.open(net.Request.get(url))?
        var got = ""
        while true {
            const r = live.next(opened.id)
            match r {
                ok(some(bs)) => {
                    const t = text.decode(bs) else {
                        return ok("bad")
                    }
                    set got = "\{got}\{t}"
                }
                ok(none) => {
                    return ok("unexpected_eof")
                }
                err(net.NetErr.closed) => {
                    return ok("\{got}:closed")
                }
                err(_) => {
                    return ok("other_err")
                }
            }
        }
        return ok(got)
    }

    /// LV5/LV6: bad_url 与 denied。
    tool check_live_err(url: String) -> String {
        return match live.open(net.Request.get(url)) {
            ok(_) => "ok"
            err(net.NetErr.bad_url(_)) => "bad_url"
            err(net.NetErr.denied(_)) => "denied"
            err(_) => "other"
        }
    }

    /// WS1/WS2/WS3/WS12: 完整收发、分片汉字、ping/pong、正常 1000 关闭。
    tool ws_roundtrip(url: String) -> Result[String, net.NetErr] uses fire {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        fire sock.send(id: id, message: net.Message.text("ping-from-x"))?
            compensate none
        const m1 = sock.next(id)?
        const text1 = match m1 {
            some(net.Message.text(s)) => s
            _ => "bad1"
        }
        const m2 = sock.next(id)?
        const eof_ok = match m2 {
            none => true
            some(_) => false
        }
        const send_after = fire sock.send(id: id, message: net.Message.text("late"))
            compensate none
        const closed_ok = match send_after {
            err(net.NetErr.closed) => true
            _ => false
        }
        return ok("\{text1}:\{eof_ok}:\{closed_ok}")
    }

    /// WS7: 拒绝连接 / bad_url / denied。
    tool check_ws_err(url: String) -> String uses fire {
        const r = fire sock.connect(net.Request.get(url))
            compensate none
        return match r {
            ok(_) => "ok"
            err(net.NetErr.refused) => "refused"
            err(net.NetErr.bad_url(_)) => "bad_url"
            err(net.NetErr.denied(_)) => "denied"
            err(_) => "other"
        }
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&dir, &out);
    let xs = out.join("n3host.Client.xs");

    let allows = vec![
        format!("127.0.0.1:{http_port}"),
        format!("127.0.0.1:{ws_port}"),
    ];

    // 执行 Live 测试
    let r_chunk = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.read_chunked={{"url":"http://127.0.0.1:{http_port}/chunked"}}"#),
    );
    assert_eq!(r_chunk, json!({"ok": "200:HelloHdr:你好-end:true:true"}), "LV1/LV2/LV10 失败: {r_chunk}");

    let r_empty = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.read_empty={{"url":"http://127.0.0.1:{http_port}/empty"}}"#),
    );
    assert_eq!(r_empty, json!({"ok": true}), "LV1 204 失败: {r_empty}");

    let r_trunc = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.read_trunc={{"url":"http://127.0.0.1:{http_port}/trunc"}}"#),
    );
    assert_eq!(r_trunc, json!({"ok": "part:closed"}), "LV4 截断响应失败: {r_trunc}");

    assert_eq!(
        call_host_json(&xs, &allows, r#"1.check_live_err={"url":"ws://127.0.0.1:9/x"}"#),
        json!("bad_url")
    );
    assert_eq!(
        call_host_json(&xs, &allows, r#"1.check_live_err={"url":"http://127.0.0.1:9/x"}"#),
        json!("denied")
    );

    // 执行 Socket 测试
    let r_ws = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.ws_roundtrip={{"url":"ws://127.0.0.1:{ws_port}/ok"}}"#),
    );
    assert_eq!(r_ws, json!({"ok": "回声OK:true:true"}), "WS1-WS3/WS12 失败: {r_ws}");

    let r_ws_rej = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.check_ws_err={{"url":"ws://127.0.0.1:{ws_port}/reject"}}"#),
    );
    assert_eq!(r_ws_rej, json!("refused"), "WS7 200 拒绝应为 refused: {r_ws_rej}");
    assert_eq!(
        call_host_json(&xs, &allows, r#"1.check_ws_err={"url":"http://127.0.0.1:9/x"}"#),
        json!("bad_url")
    );
    assert_eq!(
        call_host_json(&xs, &allows, r#"1.check_ws_err={"url":"ws://127.0.0.1:9/x"}"#),
        json!("denied")
    );

    http_srv.join().unwrap();
    ws_srv.join().unwrap();

    // LV16 & WS16: x test 未织入假提供方时给出明确提示、不联网
    fs::write(
        dir.join("missing_fake_test.x"),
        r#"test "LV16 missing FakeLive" {
    const c = weave Client
    expect c.check_live_err("http://127.0.0.1:1/x") == "ok"
}
"#,
    )
    .unwrap();
    let r_mf = Command::new(bin_path("x"))
        .args(["test", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(r_mf.status.code(), Some(1));
    let mf_out = String::from_utf8_lossy(&r_mf.stdout);
    assert!(
        mf_out.contains("std.net.Live") || mf_out.contains("std.net.Socket"),
        "LV16/WS16 缺假提供方应给出提示:\n{mf_out}"
    );

    let _ = fs::remove_dir_all(&dir);
}
