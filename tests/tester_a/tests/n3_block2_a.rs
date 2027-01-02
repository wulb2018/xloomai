//! test-02 第 2 块：N3（断线、取消、上限、时限、within 不丢包、协议违规与并发收发）。
//!
//! 覆盖：
//! - 语言侧：SL11（WebSocket/EventSource/net.stream/net.connect 提示）、SL12（spec/examples/live_chat 检查与测试）
//! - Live 宿主侧：LV3（>16MB 大正文且单块 <= 64KB）、LV7（Request.timeout 与 0 超时后恢复）、
//!   LV8（within 几毫秒不丢字节）、LV9（归属调用、跨工具、together 分支与返回即关）、
//!   LV11（双 next 同连接断线）、LV12（等 next 时同线另一工具立即可调）、
//!   LV13（64 连接上限与 65 个 too_large）、LV14（拆线立即关闭服务器连接）、LV15（http 带 key 报 denied）
//! - Socket 宿主侧：WS4（1011/4000 异常关闭与直接断开）、WS5（不合规帧回 1002/1007 并 closed）、
//!   WS6（>16MB 报 too_large 与 1009，超长 send 不断开）、WS8（自定义头与 Sec-WebSocket-Protocol 及宿主覆盖保留头）、
//!   WS9（等 next 同时并发 send 顺序一致）、WS13（within 不丢消息）、
//!   WS14（Live+Socket 混合 64 上限与关闭时发 1000 道别）、WS15（ws 带 key 报 denied）
#![cfg(target_arch = "x86_64")]

use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_n3b2_{tag}_{}_{n}",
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

fn bin_path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let p = workspace_root().join("target").join("debug").join(&file);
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

fn call_host_raw(xs: &Path, allows: &[String], call: &str) -> (Option<i32>, String, String) {
    let mut cmd = Command::new(bin_path("xhost"));
    for a in allows {
        cmd.arg("--allow-net").arg(a);
    }
    let r = cmd
        .args([xs.to_str().unwrap(), "--call-json", call])
        .output()
        .expect("run xhost");
    (
        r.status.code(),
        String::from_utf8_lossy(&r.stdout).to_string(),
        String::from_utf8_lossy(&r.stderr).to_string(),
    )
}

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
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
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
        out.push(if i + 1 < data.len() {
            T[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if i + 2 < data.len() {
            T[(n & 63) as usize] as char
        } else {
            '='
        });
        i += 3;
    }
    out
}

fn read_http_request(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    while let Ok(n) = stream.read(&mut tmp) {
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() > 16384 {
            break;
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn ws_handshake(stream: &mut TcpStream, req: &str) {
    let key = req
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("sec-websocket-key")
                .then(|| v.trim().to_string())
        })
        .expect("Sec-WebSocket-Key");
    let accept_src = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let accept = base64_encode(&sha1(accept_src.as_bytes()));
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).unwrap();
    stream.flush().unwrap();
}

fn write_ws_frame_raw(stream: &mut TcpStream, b0: u8, masked: bool, payload: &[u8]) {
    let mut hdr = vec![b0];
    let mbit = if masked { 0x80 } else { 0 };
    if payload.len() < 126 {
        hdr.push(mbit | (payload.len() as u8));
    } else if payload.len() <= 65535 {
        hdr.push(mbit | 126);
        hdr.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        hdr.push(mbit | 127);
        hdr.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    if masked {
        hdr.extend_from_slice(&[1, 2, 3, 4]);
    }
    let _ = stream.write_all(&hdr);
    if masked {
        let mut p = payload.to_vec();
        for (i, b) in p.iter_mut().enumerate() {
            *b ^= [1, 2, 3, 4][i % 4];
        }
        let _ = stream.write_all(&p);
    } else {
        let _ = stream.write_all(payload);
    }
    let _ = stream.flush();
}

fn read_ws_client_frame(stream: &mut TcpStream) -> Option<(u8, Vec<u8>, bool)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut h = [0u8; 2];
    stream.read_exact(&mut h).ok()?;
    let opcode = h[0] & 0x0F;
    let masked = (h[1] & 0x80) != 0;
    let mut len = (h[1] & 0x7F) as usize;
    if len == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).ok()?;
        len = u16::from_be_bytes(ext) as usize;
    } else if len == 127 {
        let mut ext = [0u8; 8];
        stream.read_exact(&mut ext).ok()?;
        len = u64::from_be_bytes(ext) as usize;
    }
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).ok()?;
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).ok()?;
    if masked {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Some((opcode, payload, masked))
}

// ============================================================================
// SL11 & SL12: 习惯提示 + spec/examples/live_chat 验收
// ============================================================================

#[test]
fn n3_sl11_sl12_hints_and_live_chat_example() {
    let dir = temp_dir("sl11_12");

    // SL11: WebSocket(...) / EventSource(...) / net.stream / net.connect 的报错提示说出该写哪个依赖
    let cases = [
        ("ws.x", "fn f() -> I64 {\n    const s = WebSocket(\"ws://x\")\n    return 0\n}\n", "Socket"),
        ("es.x", "fn f() -> I64 {\n    const s = EventSource(\"http://x\")\n    return 0\n}\n", "Live"),
        ("st.x", "use std.net\nfn f() -> I64 {\n    const s = net.stream(\"http://x\")\n    return 0\n}\n", "Live"),
        ("cn.x", "use std.net\nfn f() -> I64 {\n    const s = net.connect(\"ws://x\")\n    return 0\n}\n", "Socket"),
    ];
    for (name, src, want_iface) in cases {
        let p = dir.join(name);
        fs::write(&p, src).unwrap();
        let rep = x_sema::check_paths(&[p.to_str().unwrap()]).unwrap();
        assert!(
            rep.diags.iter().any(|fd| {
                let h = fd.diag.hint.as_deref().unwrap_or("");
                let m = fd.diag.message.as_str();
                h.contains(want_iface) || m.contains(want_iface)
            }),
            "SL11 {name} 的提示应提到 {want_iface}: {:?}",
            rep.diags
        );
    }

    // SL12: spec/examples/live_chat 通过 x check 和 x test
    let live_chat = workspace_root().join("spec").join("examples").join("live_chat");
    assert!(live_chat.exists(), "应存在 spec/examples/live_chat");
    let chk = Command::new(bin_path("x"))
        .args(["check", live_chat.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        chk.status.code(),
        Some(0),
        "SL12 live_chat x check 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&chk.stdout),
        String::from_utf8_lossy(&chk.stderr)
    );
    let tst = Command::new(bin_path("x"))
        .args(["test", live_chat.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        tst.status.code(),
        Some(0),
        "SL12 live_chat x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&tst.stdout),
        String::from_utf8_lossy(&tst.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Live 宿主侧：LV3, LV7, LV8, LV9, LV11, LV12, LV13, LV14, LV15(http denied)
// ============================================================================

#[test]
fn n3_live_lv3_lv7_lv8_lv9_lv11_lv12_lv13_lv14_lv15() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let hold_closed_count = Arc::new(AtomicUsize::new(0));
    let hold_closed_srv = Arc::clone(&hold_closed_count);

    let srv = thread::spawn(move || {
        let mut workers = Vec::new();
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let closed_ctr = Arc::clone(&hold_closed_srv);
                    let stop_w = Arc::clone(&stop_srv);
                    workers.push(thread::spawn(move || {
                        let _ = s.set_nonblocking(false);
                        let req = read_http_request(&mut s);
                        let line = req.lines().next().unwrap_or("");
                        if line.starts_with("GET /big20m ") {
                            // LV3: 20 MB 正文（超过 Http 的 16 MB 上限）
                            let total: usize = 20 * 1024 * 1024;
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\n\r\n"
                            );
                            if s.write_all(hdr.as_bytes()).is_err() {
                                return;
                            }
                            let block = vec![b'A'; 128 * 1024];
                            let mut sent = 0usize;
                            while sent < total {
                                let n = (total - sent).min(block.len());
                                if s.write_all(&block[..n]).is_err() {
                                    return;
                                }
                                sent += n;
                            }
                            let _ = s.flush();
                        } else if line.starts_with("GET /slow_ok ") {
                            // LV7: 4 块各隔 50ms，总计 200ms > 120ms 单块 timeout，应不超时
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
                            for i in 0..4 {
                                thread::sleep(Duration::from_millis(50));
                                let msg = format!("c{i}");
                                let chunk = format!("{:x}\r\n{msg}\r\n", msg.len());
                                if s.write_all(chunk.as_bytes()).is_err() {
                                    return;
                                }
                                let _ = s.flush();
                            }
                            let _ = s.write_all(b"0\r\n\r\n");
                            let _ = s.flush();
                        } else if line.starts_with("GET /timeout_recover ") {
                            // LV7: 第一块立即发，第二块隔 160ms（超过 80ms timeout），之后发完
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
                            let _ = s.write_all(b"5\r\nfirst\r\n");
                            let _ = s.flush();
                            thread::sleep(Duration::from_millis(160));
                            let _ = s.write_all(b"7\r\n-second\r\n0\r\n\r\n");
                            let _ = s.flush();
                        } else if line.starts_with("GET /within_stream ") {
                            // LV8: 连发 120 块小文本，穿插 8ms 停顿，配合 within 2ms 必然多次触发 OverBudget
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
                            for i in 0..120 {
                                if i % 4 == 0 {
                                    thread::sleep(Duration::from_millis(8));
                                } else {
                                    thread::sleep(Duration::from_millis(1));
                                }
                                let part = format!("{i},");
                                let chunk = format!("{:x}\r\n{part}\r\n", part.len());
                                if s.write_all(chunk.as_bytes()).is_err() {
                                    return;
                                }
                                let _ = s.flush();
                            }
                            let _ = s.write_all(b"0\r\n\r\n");
                            let _ = s.flush();
                        } else if line.starts_with("GET /hold ") {
                            // LV9 / LV11 / LV12 / LV13 / LV14: 发完响应头与第一块 "hi" 后挂起，直到客户端关闭连接
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhi\r\n");
                            let _ = s.flush();
                            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                            let mut sink = [0u8; 64];
                            let deadline = Instant::now() + Duration::from_secs(10);
                            while Instant::now() < deadline && !stop_w.load(Ordering::Relaxed) {
                                match s.read(&mut sink) {
                                    Ok(0) => {
                                        closed_ctr.fetch_add(1, Ordering::SeqCst);
                                        return;
                                    }
                                    Ok(_) => {}
                                    Err(e)
                                        if e.kind() == std::io::ErrorKind::WouldBlock
                                            || e.kind() == std::io::ErrorKind::TimedOut => {}
                                    Err(_) => {
                                        closed_ctr.fetch_add(1, Ordering::SeqCst);
                                        return;
                                    }
                                }
                            }
                        } else if line.starts_with("GET /hold_slot ") {
                            // LV13: 占住连接但不发任何正文块，直到对端关掉
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
                            let _ = s.flush();
                            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                            let mut sink = [0u8; 16];
                            let deadline = Instant::now() + Duration::from_secs(10);
                            while Instant::now() < deadline && !stop_w.load(Ordering::Relaxed) {
                                match s.read(&mut sink) {
                                    Ok(0) | Err(_) if !matches!(
                                        s.read(&mut sink),
                                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut
                                    ) => return,
                                    _ => {}
                                }
                            }
                        }
                    }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        for w in workers {
            let _ = w.join();
        }
    });

    let dir = temp_dir("live_pkg");
    fs::write(
        dir.join("x.pack"),
        format!("pack n3live2 @1.0.0\nallow net \"127.0.0.1:{port}\"\nallow key \"demo\"\n"),
    )
    .unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.net
use std.text

/// N3 Live 第二块测试线。
strand LiveSuite @1 {
    need live: net.Live@1
    var shared_id: Option[net.LiveId] = none

    /// LV3: 读 20 MB 正文，检查总字节数和每块上限 <= 65536。
    tool lv3_big_body(url: String) -> Result[String, net.NetErr] {
        const s = live.open(net.Request.get(url))?
        var total: I64 = 0
        var max_chunk: I64 = 0
        while true {
            const c = live.next(s.id)?
            match c {
                none => {
                    break
                }
                some(bs) => {
                    const n = bs.len()
                    set total = total + n
                    if n > max_chunk {
                        set max_chunk = n
                    }
                }
            }
        }
        return ok("\{total}:\{max_chunk <= 65536}")
    }

    /// LV7: 单块超时不误杀总时间长流、timeout 后可继续读不丢、timeout=0 直接 timeout。
    tool lv7_timeouts(base: String) -> Result[String, net.NetErr] {
        // 1) 总时间 200ms > 120ms，每块 50ms < 120ms -> 成功
        const r_slow = net.Request {
            method: net.Method.get,
            url: "\{base}/slow_ok",
            headers: [],
            body: Bytes.of([]),
            timeout: 120ms,
        }
        const s1 = live.open(r_slow)?
        var got1 = ""
        while true {
            const c = live.next(s1.id)?
            match c {
                none => {
                    break
                }
                some(bs) => {
                    set got1 = "\{got1}\{text.decode_lossy(bs)}"
                }
            }
        }

        // 2) 超时后继续读，内容完整
        const r_rec = net.Request {
            method: net.Method.get,
            url: "\{base}/timeout_recover",
            headers: [],
            body: Bytes.of([]),
            timeout: 80ms,
        }
        const s2 = live.open(r_rec)?
        var got2 = ""
        var saw_timeout = false
        while true {
            const r = live.next(s2.id)
            match r {
                ok(none) => {
                    break
                }
                ok(some(bs)) => {
                    set got2 = "\{got2}\{text.decode_lossy(bs)}"
                }
                err(net.NetErr.timeout) => {
                    set saw_timeout = true
                }
                err(e) => {
                    return err(e)
                }
            }
        }

        // 3) timeout = 0ms 直接返回 timeout
        const r_zero = net.Request {
            method: net.Method.get,
            url: "\{base}/slow_ok",
            headers: [],
            body: Bytes.of([]),
            timeout: 0ms,
        }
        const zero_is_timeout = match live.open(r_zero) {
            err(net.NetErr.timeout) => true
            _ => false
        }

        return ok("\{got1}:\{saw_timeout}:\{got2}:\{zero_is_timeout}")
    }

    fn next_once(id: net.LiveId) -> Result[Option[Bytes], net.NetErr] uses pay {
        return live.next(id)
    }

    /// LV8: within 2ms 反复拉取 120 块，验证多次 OverBudget 后字节完整无丢失无重复。
    tool lv8_within_no_loss(url: String) -> Result[String, net.NetErr] uses pay {
        const s = live.open(net.Request.get(url))?
        var parts: List[Bytes] = []
        var budgets: I64 = 0
        while true {
            const r = pay next_once(s.id) within 2ms
            match r {
                ok(none) => {
                    break
                }
                ok(some(bs)) => {
                    parts.push(bs)
                }
                err(OverBudget) => {
                    set budgets = budgets + 1
                }
                err(_) => {
                    return err(net.NetErr.closed)
                }
            }
        }
        const full = text.decode_lossy(Bytes.join(parts))
        var want = ""
        for i in 0..120 {
            set want = "\{want}\{i},"
        }
        return ok("\{full == want}:\{budgets > 0}")
    }

    /// LV9 / LV12 辅助：在调用持流期间从另一工具读同一编号，或验证能并发响应。
    tool ping_alive() -> String {
        return "pong"
    }

    fn open_in_branch(url: String) -> Result[net.LiveId, net.NetErr] {
        const s = live.open(net.Request.get(url))?
        return ok(s.id)
    }

    /// LV9: together 分支打开的连接在分支结束后仍归外层调用所有；返回后自动关闭。
    tool lv9_together_branch_owns_and_auto_close(url: String) -> Result[String, net.NetErr] {
        const res = together {
            opened: open_in_branch(url)
            other: ping_alive()
        }
        const id = res.opened?
        // 分支已结束，连接仍可用
        const first = live.next(id)?
        const text1 = match first {
            some(bs) => text.decode_lossy(bs)
            none => "eof"
        }
        // 记录 id 并返回（不调用 close），外层调用返回时宿主应自动关闭连接
        set shared_id = some(id)
        return ok("\{res.other}:\{text1}")
    }

    /// LV9 后续检查：调用结束后再读刚才保存的 id 应为 closed。
    tool lv9_check_saved_closed() -> String {
        const id = shared_id else {
            return "no_id"
        }
        return match live.next(id) {
            err(net.NetErr.closed) => "closed"
            ok(none) => "none"
            ok(some(_)) => "some"
            err(_) => "other_err"
        }
    }

    /// LV12: 一个分支卡在 next，同线另一个分支立刻完成。
    tool lv12_concurrent_tool_while_waiting(url: String) -> Result[String, net.NetErr] {
        const s = live.open(net.Request.get(url))?
        const first = live.next(s.id)?
        const h1 = match first {
            some(bs) => text.decode_lossy(bs)
            none => "eof"
        }
        // 下面一条 next 会阻塞在 /hold；另一分支等 15ms 后调 close，顺便验证并发工具畅通
        const r = together {
            blocked: live.next(s.id)
            other: close_after_delay(s.id)
        }
        const was_closed = match r.blocked {
            err(net.NetErr.closed) => true
            _ => false
        }
        return ok("\{h1}:\{r.other}:\{was_closed}")
    }

    fn close_after_delay(id: net.LiveId) -> String {
        wait 15ms
        live.close(id)
        return "closed_by_peer"
    }

    /// LV11: 同一连接同时有两个 next 在等 -> 线应断线。
    tool lv11_double_next_faults(url: String) -> Result[String, net.NetErr] {
        const s = live.open(net.Request.get(url))?
        const first = live.next(s.id)?
        if first.is_none() {
            return ok("eof")
        }
        const r = together {
            a: live.next(s.id)
            b: live.next(s.id)
        }
        const sa = match r.a {
            ok(_) => "ok"
            err(_) => "err"
        }
        return ok(sa)
    }

    /// LV13: 同时打开 64 个连接，第 65 个报 too_large；关一个以后再开成功。
    tool lv13_64_limit(url: String) -> Result[String, net.NetErr] {
        var ids: List[net.LiveId] = []
        for i in 0..64 {
            const keep_i = i
            if keep_i >= 0 {
                const s = live.open(net.Request.get(url))?
                ids.push(s.id)
            }
        }
        const hit_limit = match live.open(net.Request.get(url)) {
            err(net.NetErr.too_large) => true
            _ => false
        }
        live.close(ids[0])
        var reopened = false
        match live.open(net.Request.get(url)) {
            ok(s2) => {
                live.close(s2.id)
                set reopened = true
            }
            err(_) => {
                set reopened = false
            }
        }
        for id in ids {
            live.close(id)
        }
        return ok("\{hit_limit}:\{reopened}")
    }

    /// LV15(http denied): 在 http 上使用 key 必须返回 denied。
    tool lv15_http_key_denied(url: String) -> String {
        const req = net.Request.get(url).with_bearer("demo")
        return match live.open(req) {
            err(net.NetErr.denied(_)) => "denied"
            ok(_) => "ok"
            err(_) => "other"
        }
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    build_x(&dir, &out);
    let xs = out.join("n3live2.LiveSuite.xs");
    let allows = vec![format!("127.0.0.1:{port}")];
    let base = format!("http://127.0.0.1:{port}");

    // LV3
    let r3 = call_host_json(&xs, &allows, &format!(r#"1.lv3_big_body={{"url":"{base}/big20m"}}"#));
    assert_eq!(r3, json!({"ok": "20971520:true"}), "LV3 失败: {r3}");

    // LV7
    let r7 = call_host_json(&xs, &allows, &format!(r#"1.lv7_timeouts={{"base":"{base}"}}"#));
    assert_eq!(r7, json!({"ok": "c0c1c2c3:true:first-second:true"}), "LV7 失败: {r7}");

    // LV8
    let r8 = call_host_json(&xs, &allows, &format!(r#"1.lv8_within_no_loss={{"url":"{base}/within_stream"}}"#));
    assert_eq!(r8, json!({"ok": "true:true"}), "LV8 within 不丢内容失败: {r8}");

    // LV9 + LV14(服务器看到 EOF)
    let before_closed = hold_closed_count.load(Ordering::SeqCst);
    let r9 = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.lv9_together_branch_owns_and_auto_close={{"url":"{base}/hold"}}"#),
    );
    assert_eq!(r9, json!({"ok": "pong:hi"}), "LV9 失败: {r9}");
    // 宿主进程退出/调用返回后，服务器应很快看到连接关闭
    let wait_deadline = Instant::now() + Duration::from_secs(3);
    while hold_closed_count.load(Ordering::SeqCst) == before_closed && Instant::now() < wait_deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        hold_closed_count.load(Ordering::SeqCst) > before_closed,
        "LV9/LV14 调用返回后服务器应观察到连接关闭"
    );

    // LV12
    let r12 = call_host_json(
        &xs,
        &allows,
        &format!(r#"1.lv12_concurrent_tool_while_waiting={{"url":"{base}/hold"}}"#),
    );
    assert_eq!(r12, json!({"ok": "hi:closed_by_peer:true"}), "LV12 失败: {r12}");

    // LV11: 双 next 并发 -> 断线（非 0 退出且 stderr/stdout 说明重复 next）
    let (code11, out11, err11) = call_host_raw(
        &xs,
        &allows,
        &format!(r#"1.lv11_double_next_faults={{"url":"{base}/hold"}}"#),
    );
    assert_ne!(code11, Some(0), "LV11 双 next 并发应导致线断线: stdout={out11}\nstderr={err11}");

    // LV13: 64 连接上限
    let r13 = call_host_json(&xs, &allows, &format!(r#"1.lv13_64_limit={{"url":"{base}/hold_slot"}}"#));
    assert_eq!(r13, json!({"ok": "true:true"}), "LV13 64 上限失败: {r13}");

    // LV15(http denied)
    let r15 = call_host_json(&xs, &allows, &format!(r#"1.lv15_http_key_denied={{"url":"{base}/slow_ok"}}"#));
    assert_eq!(r15, json!("denied"), "LV15 http 带 key 应为 denied: {r15}");

    stop.store(true, Ordering::SeqCst);
    let _ = srv.join();
    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Socket 宿主侧：WS4, WS5, WS6, WS8, WS9, WS13, WS14, WS15(ws denied)
// ============================================================================

#[test]
fn n3_socket_ws4_ws5_ws6_ws8_ws9_ws13_ws14_ws15() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let recorded_close_codes: Arc<Mutex<Vec<(String, Option<u16>)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let codes_srv = Arc::clone(&recorded_close_codes);
    let captured_headers: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let headers_srv = Arc::clone(&captured_headers);
    let ws9_received: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let ws9_srv = Arc::clone(&ws9_received);

    let srv = thread::spawn(move || {
        let mut workers = Vec::new();
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut s, _)) => {
                    let codes = Arc::clone(&codes_srv);
                    let hdrs = Arc::clone(&headers_srv);
                    let ws9_log = Arc::clone(&ws9_srv);
                    let stop_w = Arc::clone(&stop_srv);
                    workers.push(thread::spawn(move || {
                        let _ = s.set_nonblocking(false);
                        let req = read_http_request(&mut s);
                        let line = req.lines().next().unwrap_or("");
                        if line.starts_with("GET /ws4_1011 ") {
                            ws_handshake(&mut s, &req);
                            write_ws_frame_raw(&mut s, 0x81, false, b"before-1011");
                            write_ws_frame_raw(&mut s, 0x88, false, &1011u16.to_be_bytes());
                        } else if line.starts_with("GET /ws4_drop ") {
                            ws_handshake(&mut s, &req);
                            write_ws_frame_raw(&mut s, 0x81, false, b"before-drop");
                            // 直接断开不发 close 帧
                        } else if line.starts_with("GET /ws5_masked ") {
                            ws_handshake(&mut s, &req);
                            write_ws_frame_raw(&mut s, 0x81, true, b"bad");
                            let code = read_ws_client_frame(&mut s).and_then(|(op, p, _)| {
                                (op == 8 && p.len() >= 2)
                                    .then(|| u16::from_be_bytes([p[0], p[1]]))
                            });
                            codes.lock().unwrap().push(("masked".into(), code));
                        } else if line.starts_with("GET /ws5_rsv ") {
                            ws_handshake(&mut s, &req);
                            write_ws_frame_raw(&mut s, 0xC1, false, b"rsv1");
                            let code = read_ws_client_frame(&mut s).and_then(|(op, p, _)| {
                                (op == 8 && p.len() >= 2)
                                    .then(|| u16::from_be_bytes([p[0], p[1]]))
                            });
                            codes.lock().unwrap().push(("rsv".into(), code));
                        } else if line.starts_with("GET /ws5_badutf8 ") {
                            ws_handshake(&mut s, &req);
                            write_ws_frame_raw(&mut s, 0x81, false, &[0xFF, 0xFE]);
                            let code = read_ws_client_frame(&mut s).and_then(|(op, p, _)| {
                                (op == 8 && p.len() >= 2)
                                    .then(|| u16::from_be_bytes([p[0], p[1]]))
                            });
                            codes.lock().unwrap().push(("badutf8".into(), code));
                        } else if line.starts_with("GET /ws6_huge_hdr ") {
                            ws_handshake(&mut s, &req);
                            // 声明一个 >16MB 的帧（天文数字长度），宿主应立刻报 too_large 并回 1009
                            let mut hdr = vec![0x82, 127];
                            hdr.extend_from_slice(&(100u64 * 1024 * 1024).to_be_bytes());
                            let _ = s.write_all(&hdr);
                            let _ = s.flush();
                            let code = read_ws_client_frame(&mut s).and_then(|(op, p, _)| {
                                (op == 8 && p.len() >= 2)
                                    .then(|| u16::from_be_bytes([p[0], p[1]]))
                            });
                            codes.lock().unwrap().push(("huge".into(), code));
                        } else if line.starts_with("GET /ws6_send_ok ") {
                            ws_handshake(&mut s, &req);
                            // 客户端尝试发 >16MB 失败后，应再发一条 "still-ok"，然后收到 1000 close
                            if let Some((op, payload, _)) = read_ws_client_frame(&mut s) {
                                if op == 1 {
                                    write_ws_frame_raw(&mut s, 0x81, false, &payload);
                                }
                            }
                            if let Some((op, p, _)) = read_ws_client_frame(&mut s) {
                                let code = (op == 8 && p.len() >= 2)
                                    .then(|| u16::from_be_bytes([p[0], p[1]]));
                                codes.lock().unwrap().push(("ws14_close".into(), code));
                            }
                        } else if line.starts_with("GET /ws8_headers ") {
                            *hdrs.lock().unwrap() = req.clone();
                            ws_handshake(&mut s, &req);
                            write_ws_frame_raw(&mut s, 0x88, false, &1000u16.to_be_bytes());
                        } else if line.starts_with("GET /ws9_bidir ") {
                            ws_handshake(&mut s, &req);
                            // 读客户端连续发来的 50 条消息，然后发一条 "done" + 1000 关闭
                            let mut got = Vec::new();
                            for _ in 0..50 {
                                if let Some((1, payload, _)) = read_ws_client_frame(&mut s) {
                                    got.push(String::from_utf8_lossy(&payload).to_string());
                                }
                            }
                            *ws9_log.lock().unwrap() = got;
                            write_ws_frame_raw(&mut s, 0x81, false, b"done");
                            write_ws_frame_raw(&mut s, 0x88, false, &1000u16.to_be_bytes());
                        } else if line.starts_with("GET /ws13_within ") {
                            ws_handshake(&mut s, &req);
                            for i in 0..120 {
                                if i % 4 == 0 {
                                    thread::sleep(Duration::from_millis(8));
                                } else {
                                    thread::sleep(Duration::from_millis(1));
                                }
                                let msg = format!("{i}");
                                write_ws_frame_raw(&mut s, 0x81, false, msg.as_bytes());
                            }
                            write_ws_frame_raw(&mut s, 0x88, false, &1000u16.to_be_bytes());
                        } else if line.starts_with("GET /ws14_slot ") {
                            ws_handshake(&mut s, &req);
                            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                            let deadline = Instant::now() + Duration::from_secs(10);
                            while Instant::now() < deadline && !stop_w.load(Ordering::Relaxed) {
                                if let Some((8, _, _)) = read_ws_client_frame(&mut s) {
                                    return;
                                }
                            }
                        } else if line.starts_with("GET /live_slot ") {
                            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n");
                            let _ = s.flush();
                            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
                            let mut sink = [0u8; 8];
                            let deadline = Instant::now() + Duration::from_secs(10);
                            while Instant::now() < deadline && !stop_w.load(Ordering::Relaxed) {
                                if matches!(s.read(&mut sink), Ok(0)) {
                                    return;
                                }
                            }
                        }
                    }));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        for w in workers {
            let _ = w.join();
        }
    });

    let dir = temp_dir("ws_pkg");
    fs::write(
        dir.join("x.pack"),
        format!("pack n3ws2 @1.0.0\nallow net \"127.0.0.1:{port}\"\nallow key \"demo\"\n"),
    )
    .unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.net

/// N3 Socket 第二块测试线。
strand WsSuite @1 {
    need live: net.Live@1
    need sock: net.Socket@1

    /// WS4: 1011 关闭与直接断开 -> 前面的消息完整，然后 closed。
    tool ws4_abnormal(url: String) -> Result[String, net.NetErr] uses fire {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        const m1 = sock.next(id)?
        const s1 = match m1 {
            some(net.Message.text(t)) => t
            _ => "bad"
        }
        const m2 = sock.next(id)
        const s2 = match m2 {
            err(net.NetErr.closed) => "closed"
            ok(none) => "none"
            _ => "other"
        }
        return ok("\{s1}:\{s2}")
    }

    /// WS5: 不合规帧 -> next 返回 closed。
    tool ws5_expect_closed(url: String) -> Result[String, net.NetErr] uses fire {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        return match sock.next(id) {
            err(net.NetErr.closed) => ok("closed")
            err(net.NetErr.too_large) => ok("too_large")
            ok(none) => ok("none")
            _ => ok("other")
        }
    }

    /// WS6: 发超过 16MB 报 too_large 且连接还能继续用。
    tool ws6_send_too_large_still_usable(url: String) -> Result[String, net.NetErr] uses fire {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        // 构造 > 16MB 字符串
        var chunk = "a"
        for i in 0..24 {
            const keep_i = i
            if keep_i >= 0 {
                set chunk = "\{chunk}\{chunk}"
            }
        }
        const big = "\{chunk}x"
        const r_big = fire sock.send(id: id, message: net.Message.text(big))
            compensate none
        const too_big = match r_big {
            err(net.NetErr.too_large) => true
            _ => false
        }
        fire sock.send(id: id, message: net.Message.text("still-ok"))?
            compensate none
        const reply = sock.next(id)?
        const echoed = match reply {
            some(net.Message.text(t)) => t
            _ => "bad"
        }
        sock.close(id)
        return ok("\{too_big}:\{echoed}")
    }

    /// WS8: 自定义头部与 Sec-WebSocket-Protocol，尝试覆盖 Sec-WebSocket-Key 不应生效。
    tool ws8_headers(url: String) -> Result[Bool, net.NetErr] uses fire {
        const req0 = net.Request.get(url)
        const req1 = req0.with_header(name: "X-Demo", value: "abc123")
        const req2 = req1.with_header(name: "Sec-WebSocket-Protocol", value: "chat-v1")
        const req = req2.with_header(name: "Sec-WebSocket-Key", value: "FAKEKEY")
        const id = fire sock.connect(req)?
            compensate none
        const m = sock.next(id)?
        return ok(m.is_none())
    }

    fn send_50(id: net.SocketId) -> Result[Bool, net.NetErr] uses fire {
        wait 10ms
        for i in 0..50 {
            fire sock.send(id: id, message: net.Message.text("m\{i}"))?
                compensate none
        }
        return ok(true)
    }

    /// WS9: 一边等 next，另一边连续 send 50 条。
    tool ws9_bidir(url: String) -> Result[String, net.NetErr] uses fire {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        const r = together {
            msg: sock.next(id)
            sent: fire send_50(id) compensate none
        }
        const ok_sent = r.sent?
        const m = r.msg?
        const t = match m {
            some(net.Message.text(s)) => s
            _ => "bad"
        }
        return ok("\{ok_sent}:\{t}")
    }

    fn ws_next_pay(id: net.SocketId) -> Result[Option[net.Message], net.NetErr] uses pay {
        return sock.next(id)
    }

    /// WS13: within 2ms 收 120 条消息，多次 OverBudget 后一条不少、不重、不乱。
    tool ws13_within_no_loss(url: String) -> Result[String, net.NetErr] uses fire, pay {
        const id = fire sock.connect(net.Request.get(url))?
            compensate none
        var got: List[String] = []
        var budgets: I64 = 0
        while true {
            const r = pay ws_next_pay(id) within 2ms
            match r {
                ok(none) => {
                    break
                }
                ok(some(net.Message.text(t))) => {
                    got.push(t)
                }
                ok(some(_)) => {
                    return ok("unexpected_bin")
                }
                err(OverBudget) => {
                    set budgets = budgets + 1
                }
                err(_) => {
                    return err(net.NetErr.closed)
                }
            }
        }
        var ok_all = got.len() == 120
        if ok_all {
            for i in 0..120 {
                if got[i] != "\{i}" {
                    set ok_all = false
                }
            }
        }
        return ok("\{ok_all}:\{budgets > 0}")
    }

    /// WS14: Live 与 Socket 合起来共 64 个上限，第 65 个报 too_large。
    tool ws14_mixed_64_limit(live_url: String, ws_url: String) -> Result[Bool, net.NetErr] uses fire {
        var lids: List[net.LiveId] = []
        var sids: List[net.SocketId] = []
        for i in 0..32 {
            const keep_i = i
            if keep_i >= 0 {
                const l = live.open(net.Request.get(live_url))?
                lids.push(l.id)
                const s = fire sock.connect(net.Request.get(ws_url))?
                    compensate none
                sids.push(s)
            }
        }
        const extra_ws = fire sock.connect(net.Request.get(ws_url))
            compensate none
        const hit_ws = match extra_ws {
            err(net.NetErr.too_large) => true
            _ => false
        }
        const hit_live = match live.open(net.Request.get(live_url)) {
            err(net.NetErr.too_large) => true
            _ => false
        }
        for l in lids {
            live.close(l)
        }
        for s in sids {
            sock.close(s)
        }
        return ok(hit_ws and hit_live)
    }

    /// WS15(ws denied): 在 ws 上带 key 必须返回 denied。
    tool ws15_ws_key_denied(url: String) -> String uses fire {
        const req = net.Request.get(url).with_bearer("demo")
        const r = fire sock.connect(req)
            compensate none
        return match r {
            err(net.NetErr.denied(_)) => "denied"
            ok(_) => "ok"
            err(_) => "other"
        }
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    build_x(&dir, &out);
    let xs = out.join("n3ws2.WsSuite.xs");
    let allows = vec![format!("127.0.0.1:{port}")];
    let ws_base = format!("ws://127.0.0.1:{port}");
    let http_base = format!("http://127.0.0.1:{port}");

    // WS4
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws4_abnormal={{"url":"{ws_base}/ws4_1011"}}"#)),
        json!({"ok": "before-1011:closed"})
    );
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws4_abnormal={{"url":"{ws_base}/ws4_drop"}}"#)),
        json!({"ok": "before-drop:closed"})
    );

    // WS5
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws5_expect_closed={{"url":"{ws_base}/ws5_masked"}}"#)),
        json!({"ok": "closed"})
    );
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws5_expect_closed={{"url":"{ws_base}/ws5_rsv"}}"#)),
        json!({"ok": "closed"})
    );
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws5_expect_closed={{"url":"{ws_base}/ws5_badutf8"}}"#)),
        json!({"ok": "closed"})
    );

    // WS6
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws5_expect_closed={{"url":"{ws_base}/ws6_huge_hdr"}}"#)),
        json!({"ok": "too_large"})
    );
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws6_send_too_large_still_usable={{"url":"{ws_base}/ws6_send_ok"}}"#)),
        json!({"ok": "true:still-ok"})
    );

    // WS8
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws8_headers={{"url":"{ws_base}/ws8_headers"}}"#)),
        json!({"ok": true})
    );
    {
        let h = captured_headers.lock().unwrap();
        let low = h.to_ascii_lowercase();
        assert!(low.contains("x-demo: abc123"), "WS8 自定义头应发出:\n{h}");
        assert!(low.contains("sec-websocket-protocol: chat-v1"), "WS8 子协议头应发出:\n{h}");
        assert!(!h.contains("FAKEKEY"), "WS8 宿主应覆盖用户写的 Sec-WebSocket-Key:\n{h}");
    }

    // WS9
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws9_bidir={{"url":"{ws_base}/ws9_bidir"}}"#)),
        json!({"ok": "true:done"})
    );
    {
        let msgs = ws9_received.lock().unwrap();
        let expected: Vec<String> = (0..50).map(|i| format!("m{i}")).collect();
        assert_eq!(*msgs, expected, "WS9 50 条并发 send 应顺序完整");
    }

    // WS13
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws13_within_no_loss={{"url":"{ws_base}/ws13_within"}}"#)),
        json!({"ok": "true:true"})
    );

    // WS14: Live + Socket 混合 64 上限
    assert_eq!(
        call_host_json(
            &xs,
            &allows,
            &format!(r#"1.ws14_mixed_64_limit={{"live_url":"{http_base}/live_slot","ws_url":"{ws_base}/ws14_slot"}}"#),
        ),
        json!({"ok": true})
    );

    // WS15(ws denied)
    assert_eq!(
        call_host_json(&xs, &allows, &format!(r#"1.ws15_ws_key_denied={{"url":"{ws_base}/ws8_headers"}}"#)),
        json!("denied")
    );

    stop.store(true, Ordering::SeqCst);
    let _ = srv.join();

    // 核对 WS5 / WS6 / WS14 服务端收到的 close code
    let codes = recorded_close_codes.lock().unwrap();
    let get_code = |tag: &str| codes.iter().find(|(k, _)| k == tag).and_then(|(_, c)| *c);
    assert_eq!(get_code("masked"), Some(1002), "WS5 masked 应回 1002: {codes:?}");
    assert_eq!(get_code("rsv"), Some(1002), "WS5 rsv 应回 1002: {codes:?}");
    assert_eq!(get_code("badutf8"), Some(1007), "WS5 非法 UTF-8 应回 1007: {codes:?}");
    assert_eq!(get_code("huge"), Some(1009), "WS6 超长帧应回 1009: {codes:?}");
    assert_eq!(get_code("ws14_close"), Some(1000), "WS14 close 应回 1000: {codes:?}");

    let _ = fs::remove_dir_all(&dir);
}
