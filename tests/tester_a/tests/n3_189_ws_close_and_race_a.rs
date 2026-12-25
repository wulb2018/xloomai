#![cfg(target_arch = "x86_64")]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "xloom_{prefix}_{}_{}_{}",
        std::process::id(),
        nanos,
        n
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_x(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("x"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute x")
}

fn run_xhost(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("xhost"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute xhost")
}

/// Minimal SHA-1 + Base64 for RFC 6455 Sec-WebSocket-Accept handshake (no extra crates needed).
fn ws_accept_key(client_key: &str) -> String {
    let mut input = Vec::new();
    input.extend_from_slice(client_key.trim().as_bytes());
    input.extend_from_slice(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
    let digest = sha1(&input);
    b64_encode(&digest)
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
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
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, &word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn b64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn ws_handshake(stream: &mut TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let path = first.split_whitespace().nth(1)?.to_string();
    let mut key = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("sec-websocket-key") {
                key = v.trim().to_string();
            }
        }
    }
    let accept = ws_accept_key(&key);
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).ok()?;
    stream.flush().ok()?;
    Some(path)
}

fn ws_write_frame(stream: &mut TcpStream, fin: bool, opcode: u8, payload: &[u8]) {
    let mut frame = Vec::with_capacity(2 + payload.len());
    frame.push((if fin { 0x80 } else { 0x00 }) | (opcode & 0x0F));
    frame.push(payload.len() as u8);
    frame.extend_from_slice(payload);
    let _ = stream.write_all(&frame);
    let _ = stream.flush();
}

fn ws_read_client_frame(stream: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).ok()?;
    let opcode = hdr[0] & 0x0F;
    let masked = (hdr[1] & 0x80) != 0;
    let len = (hdr[1] & 0x7F) as usize;
    let mut mask = [0u8; 4];
    if masked {
        stream.read_exact(&mut mask).ok()?;
    }
    let mut data = vec![0u8; len];
    stream.read_exact(&mut data).ok()?;
    if masked {
        for (i, b) in data.iter_mut().enumerate() {
            *b ^= mask[i % 4];
        }
    }
    Some((opcode, data))
}

/// Covers N3-189-codex.md items 1-2:
/// - /normal: server sends ping, multi-frame UTF-8 ("你好"), and 1000 close frame;
///   client receives full UTF-8, then EOF (none), then send("late") returns closed & server never receives "late".
/// - /abrupt: server closes TCP with FIN without close frame; client sees closed.
#[test]
fn n3_189_ws_close_frame_abrupt_fin_and_send_after_terminal() {
    let root = workspace_root();
    let dir = temp_dir("n3_189_ws");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback ws");
    let addr = listener.local_addr().unwrap();
    let saw_late = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));

    let saw_late_s = saw_late.clone();
    let stop_s = stop.clone();
    let srv = thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while !stop_s.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    let late_flag = saw_late_s.clone();
                    thread::spawn(move || {
                        let Some(path) = ws_handshake(&mut stream) else {
                            return;
                        };
                        if path == "/normal" {
                            // 1. Send ping
                            ws_write_frame(&mut stream, true, 0x9, b"hi");
                            // 2. Send multi-frame UTF-8 ("你好" = E4 BD A0 E5 A5 BD split across 2 frames)
                            ws_write_frame(&mut stream, false, 0x1, &[0xE4, 0xBD, 0xA0, 0xE5]);
                            ws_write_frame(&mut stream, true, 0x0, &[0xA5, 0xBD]);
                            // 3. Normal 1000 close frame
                            ws_write_frame(&mut stream, true, 0x8, &1000u16.to_be_bytes());
                            // Read any client frames (pong / close) and verify "late" never arrives
                            while let Some((op, data)) = ws_read_client_frame(&mut stream) {
                                if op == 0x1 && data == b"late" {
                                    late_flag.store(true, Ordering::SeqCst);
                                }
                                if op == 0x8 {
                                    break;
                                }
                            }
                            let _ = stream.shutdown(Shutdown::Both);
                        } else if path == "/abrupt" {
                            // Abrupt FIN with no close frame
                            let _ = stream.shutdown(Shutdown::Both);
                        }
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        format!("pack ws189 @1.0.0\nallow net \"127.0.0.1:{}\"\n", addr.port()),
    )
    .unwrap();
    let src = pkg.join("ws_probe.x");
    fs::write(
        &src,
        r#"use std.net

/// N3-189 WebSocket close & post-terminal send probe.
strand WsProbe @1 {
    need ws: net.Socket@1

    /// Connect to /normal, read fragmented UTF-8 + EOF, then try sending "late".
    /// url: ws url
    tool test_normal(url: String) -> Result[String, net.NetErr] uses fire {
        resource s = fire ws.connect(net.Request.get(url))? compensate none
        const m1 = ws.next(s)?
        const text1 = match m1 {
            some(msg) => match msg {
                text(t) => t
                _ => "bin"
            }
            none => "early_eof"
        }
        const m2 = ws.next(s)?
        const eof_ok = match m2 {
            none => "eof"
            some(_) => "extra"
        }
        const late_res = fire ws.send(id: s, message: net.Message.text("late")) compensate none
        const late_tag = match late_res {
            ok(_) => "unexpected_ok"
            err(e) => match e {
                closed => "closed"
                _ => "other_err"
            }
        }
        ws.close(s)
        return ok("\{text1}|\{eof_ok}|\{late_tag}")
    }

    /// Connect to /abrupt (TCP FIN without close frame) and verify closed error.
    /// url: ws url
    tool test_abrupt(url: String) -> Result[String, net.NetErr] uses fire {
        resource s = fire ws.connect(net.Request.get(url))? compensate none
        const m = ws.next(s)
        const tag = match m {
            ok(_) => "unexpected_ok"
            err(e) => match e {
                closed => "closed"
                _ => "other_err"
            }
        }
        ws.close(s)
        return ok(tag)
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("build");
    let b = run_x(&["build", "--out", out_dir.to_str().unwrap(), pkg.to_str().unwrap()], &root);
    assert!(
        b.status.success(),
        "build ws_probe failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = fs::read_dir(&out_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|ext| ext == "xs"))
        .expect("missing built .xs in out_dir");
    let allow_net = format!("127.0.0.1:{}", addr.port());

    let normal_url = format!("ws://{addr}/normal");
    let call_normal = format!("1.test_normal={}", serde_json::json!({"url": normal_url}));
    let r1 = run_xhost(
        &[
            "--allow-net",
            &allow_net,
            xs.to_str().unwrap(),
            "--call-json",
            &call_normal,
        ],
        &root,
    );
    assert!(
        r1.status.success(),
        "N3-189 test_normal failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&r1.stdout),
        String::from_utf8_lossy(&r1.stderr)
    );
    let out1 = String::from_utf8_lossy(&r1.stdout);
    assert!(
        out1.contains("你好|eof|closed"),
        "N3-189 normal close expected 你好|eof|closed, got: {out1}"
    );
    assert!(
        !saw_late.load(Ordering::SeqCst),
        "N3-189 peer must NEVER receive 'late' after terminal close"
    );

    let abrupt_url = format!("ws://{addr}/abrupt");
    let call_abrupt = format!("1.test_abrupt={}", serde_json::json!({"url": abrupt_url}));
    let r2 = run_xhost(
        &[
            "--allow-net",
            &allow_net,
            xs.to_str().unwrap(),
            "--call-json",
            &call_abrupt,
        ],
        &root,
    );
    assert!(
        r2.status.success(),
        "N3-189 test_abrupt failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&r2.stdout),
        String::from_utf8_lossy(&r2.stderr)
    );
    let out2 = String::from_utf8_lossy(&r2.stdout);
    assert!(
        out2.contains("closed"),
        "N3-189 abrupt FIN expected closed, got: {out2}"
    );

    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();
    let _ = fs::remove_dir_all(&dir);
}
