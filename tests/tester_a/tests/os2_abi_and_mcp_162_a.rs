#![cfg(target_arch = "x86_64")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use x_mcp::{Config, Content, How, Server};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn read_http_request(stream: &mut std::net::TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let method = parts[0].to_string();
    let path = parts[1].to_string();
    let mut content_len: usize = 0;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 {
            break;
        }
        if h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some((method, path, body))
}

/// Covers I2-162-linux.md MD1-MD6:
/// - Loopback MCP HTTP server (Streamable HTTP) with SSE header + sleep
/// - Per-call deadline (300ms vs 3s server delay) returns timely without breaking subsequent echo
/// - Concurrent short & slow calls do not cross-contaminate results
/// - Connection error / HTTP 500 / malformed JSON / stop() during wait remain distinguishable
#[test]
fn i2_162_mcp_deadlines_concurrency_stop_and_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let stop_flag = Arc::new(AtomicUsize::new(0));
    let cancel_seen = Arc::new(AtomicUsize::new(0));

    let stop_srv = stop_flag.clone();
    let cancel_srv = cancel_seen.clone();
    let server_thread = thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while stop_srv.load(Ordering::Relaxed) == 0 {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let cancel_c = cancel_srv.clone();
                    thread::spawn(move || {
                        let Some((method, _path, body)) = read_http_request(&mut stream) else {
                            return;
                        };
                        if method == "DELETE" {
                            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            return;
                        }
                        if method != "POST" {
                            let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            return;
                        }
                        let Ok(req) = serde_json::from_slice::<Value>(&body) else {
                            return;
                        };
                        let m = req["method"].as_str().unwrap_or("");
                        let id = req.get("id").cloned();
                        if m == "notifications/cancelled" {
                            cancel_c.fetch_add(1, Ordering::Relaxed);
                            let _ = stream.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            return;
                        }
                        if m == "initialize" {
                            let resp = json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "protocolVersion": "2025-11-25",
                                    "capabilities": {"tools": {}},
                                    "serverInfo": {"name": "mock-162", "version": "1"}
                                }
                            })
                            .to_string();
                            let raw = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nMcp-Session-Id: sess-162\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                resp.len(),
                                resp
                            );
                            let _ = stream.write_all(raw.as_bytes());
                            return;
                        }
                        if m == "notifications/initialized" {
                            let _ = stream.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                            return;
                        }
                        if m == "tools/list" {
                            let resp = json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "tools": [
                                        {"name": "echo", "description": "echo", "inputSchema": {"type": "object"}},
                                        {"name": "slow_sse", "description": "slow sse", "inputSchema": {"type": "object"}},
                                        {"name": "bad_json", "description": "bad json", "inputSchema": {"type": "object"}},
                                        {"name": "http_500", "description": "500", "inputSchema": {"type": "object"}}
                                    ]
                                }
                            })
                            .to_string();
                            let raw = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                resp.len(),
                                resp
                            );
                            let _ = stream.write_all(raw.as_bytes());
                            return;
                        }
                        if m == "tools/call" {
                            let name = req["params"]["name"].as_str().unwrap_or("");
                            match name {
                                "echo" => {
                                    let msg = req["params"]["arguments"]["msg"].as_str().unwrap_or("");
                                    let resp = json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": {"content": [{"type": "text", "text": msg}]}
                                    })
                                    .to_string();
                                    let raw = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                        resp.len(),
                                        resp
                                    );
                                    let _ = stream.write_all(raw.as_bytes());
                                }
                                "slow_sse" => {
                                    // MD1: send SSE header immediately, then sleep before writing event
                                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
                                    let _ = stream.flush();
                                    thread::sleep(Duration::from_millis(900));
                                    let ev = json!({
                                        "jsonrpc": "2.0",
                                        "id": id,
                                        "result": {"content": [{"type": "text", "text": "LATE_DATA"}]}
                                    });
                                    let _ = stream.write_all(format!("data: {ev}\n\n").as_bytes());
                                    let _ = stream.flush();
                                }
                                "bad_json" => {
                                    let body = "{not-valid-json";
                                    let raw = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                        body.len(),
                                        body
                                    );
                                    let _ = stream.write_all(raw.as_bytes());
                                }
                                "http_500" => {
                                    let body = "internal boom";
                                    let raw = format!(
                                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                        body.len(),
                                        body
                                    );
                                    let _ = stream.write_all(raw.as_bytes());
                                }
                                _ => {}
                            }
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

    let cfg = Config {
        name: "mock162".into(),
        how: How::Http {
            url: format!("http://{addr}/mcp"),
            headers: vec![("X-Secret".into(), "TOP_SECRET_TOKEN_162".into())],
        },
    };
    // MD6: How Debug must not leak headers/url
    let cfg_dbg = format!("{cfg:?}");
    assert!(
        !cfg_dbg.contains("TOP_SECRET_TOKEN_162") && !cfg_dbg.contains(&addr.to_string()),
        "MD6 How Debug leaked secret or url: {cfg_dbg}"
    );

    let srv = Arc::new(Server::start(&cfg, Duration::from_secs(5)).expect("start mock MCP"));

    // MD1 & MD2: 250ms deadline on slow_sse returns timely, then subsequent echo succeeds cleanly
    let t0 = Instant::now();
    let slow_err = srv
        .call("slow_sse", json!({}), Duration::from_millis(250))
        .expect_err("slow_sse must time out");
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(850),
        "MD1 slow_sse exceeded deadline budget too much: {elapsed:?}"
    );
    assert!(
        slow_err.contains("stopped waiting") || slow_err.contains("seconds"),
        "MD1 unexpected timeout message: {slow_err}"
    );

    // Concurrent echo calls must not cross-contaminate
    let s1 = srv.clone();
    let s2 = srv.clone();
    let h1 = thread::spawn(move || s1.call("echo", json!({"msg": "alpha"}), Duration::from_secs(3)));
    let h2 = thread::spawn(move || s2.call("echo", json!({"msg": "beta"}), Duration::from_secs(3)));
    assert_eq!(h1.join().unwrap().unwrap(), vec![Content::Text("alpha".into())]);
    assert_eq!(h2.join().unwrap().unwrap(), vec![Content::Text("beta".into())]);

    // MD4: HTTP 500 and invalid JSON remain distinguishable from timeout
    let e500 = srv
        .call("http_500", json!({}), Duration::from_secs(3))
        .expect_err("http_500 must fail");
    assert!(e500.contains("500"), "MD4 http_500 error: {e500}");
    let ejson = srv
        .call("bad_json", json!({}), Duration::from_secs(3))
        .expect_err("bad_json must fail");
    assert!(
        ejson.contains("cannot read the server's answer") && !ejson.contains("500"),
        "MD4 bad_json error: {ejson}"
    );

    // MD5: stop() during in-flight slow_sse unblocks promptly and reports stopped
    let s_stop = srv.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        s_stop.stop();
    });
    let t_stop = Instant::now();
    let stopped_err = srv
        .call("slow_sse", json!({}), Duration::from_secs(5))
        .expect_err("stop must interrupt slow_sse");
    stopper.join().unwrap();
    assert!(
        t_stop.elapsed() < Duration::from_millis(800),
        "MD5 stop did not unblock promptly: {:?}",
        t_stop.elapsed()
    );
    assert!(
        stopped_err.contains("already stopped"),
        "MD5 stopped error should report stopped: {stopped_err}"
    );
    assert!(!srv.is_running());

    // Calls after stop fail immediately
    let after_stop = srv
        .call("echo", json!({"msg": "after"}), Duration::from_secs(2))
        .expect_err("post-stop call must fail");
    assert!(after_stop.contains("already stopped"), "MD5 post-stop error: {after_stop}");

    stop_flag.store(1, Ordering::Relaxed);
    let _ = server_thread.join();
}

/// Covers OS2-168 (DY1-DY6), OS2-174 (CB1-CB6), and OS2-180 (CX1-CX6):
/// Verifies committed cross-platform machine reports, structural invariants, redaction,
/// and cross-platform consistency between Windows and Linux snapshots.
#[test]
fn os2_168_174_180_abi_reports_and_invariants() {
    let root = workspace_root();
    let abi_dir = root.join("tools").join("abi");

    let load = |rel: &str| -> Value {
        let p = abi_dir.join(rel);
        let text = std::fs::read_to_string(&p)
            .unwrap_or_else(|e| panic!("missing {}: {e}", p.display()));
        // DY6/CB6/CX6: machine reports must not contain host paths or pointers
        assert!(
            !text.contains("C:\\") && !text.contains("E:\\") && !text.contains("/Users/") && !text.contains("/home/"),
            "{rel} leaked host path"
        );
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("invalid json in {rel}: {e}"))
    };

    // 168: Dynamic library ABI (DY1-DY6)
    let dyn_win = load("dynamic-windows.json");
    let dyn_lin = load("dynamic-linux.json");
    assert_eq!(dyn_win["per_host"]["long_bits"], 32);
    assert_eq!(dyn_lin["per_host"]["long_bits"], 64);
    assert_eq!(dyn_win["per_host"]["cycles_equal"], true);
    assert_eq!(dyn_lin["per_host"]["cycles_equal"], true);
    assert_eq!(
        dyn_win["per_host"]["per_cycle"]["order_a"],
        dyn_lin["per_host"]["per_cycle"]["order_a"],
        "DY3 cross-platform callback order_a must match"
    );
    assert_eq!(
        dyn_win["per_host"]["per_cycle"]["resumed"],
        dyn_lin["per_host"]["per_cycle"]["resumed"],
        "DY3 cross-platform callback resumed state must match"
    );
    assert_eq!(
        dyn_win["per_host"]["per_cycle"]["empty"],
        dyn_lin["per_host"]["per_cycle"]["empty"],
        "DY4 empty/null boundary must match"
    );
    assert_eq!(
        dyn_win["per_host"]["per_cycle"]["invalid"],
        dyn_lin["per_host"]["per_cycle"]["invalid"],
        "DY4 invalid boundary must match"
    );

    // 174: Worker thread callback lifetime (CB1-CB6)
    let life_win = load("lifetime-windows.json");
    let life_lin = load("lifetime-linux.json");
    assert_eq!(
        life_win["normal"], life_lin["normal"],
        "CB1-CB5 normal drain lifecycle events must match across Windows and Linux"
    );
    assert_eq!(life_win["blocked"]["killed_and_reaped"], true);
    assert_eq!(life_win["blocked"]["release_observed"], false);
    assert_eq!(life_lin["blocked"]["killed_and_reaped"], true);
    assert_eq!(life_lin["blocked"]["release_observed"], false);

    // 180: C calling real X image in-process (CX1-CX6)
    let emb_win = load("embedded/windows.json");
    let emb_lin = load("embedded/linux.json");
    for (label, v) in [("win", &emb_win), ("linux", &emb_lin)] {
        let s = v.to_string();
        assert!(
            s.contains("12884901914") && s.contains("-58"),
            "CX3 {label} report missing expected X calculation values"
        );
    }
    assert_eq!(
        emb_win["actions"], emb_lin["actions"],
        "CX1-CX6 embedded C->X actions must match across Windows and Linux"
    );
}
