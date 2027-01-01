//! Local-only MCP observations. The driver sets a hard wall clock limit.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};
use x_mcp::{Config, How, Server};

const BIG: usize = 8 * 1024 * 1024;
const SSE: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";

fn accept(site: &TcpListener) -> (BufReader<TcpStream>, usize) {
    let (tcp, remote) = site.accept().unwrap();
    assert!(remote.ip().is_loopback());
    tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut stream = BufReader::new(tcp);
    let mut size = None;
    for _ in 0..48 {
        let mut line = String::new();
        stream.by_ref().take(4096).read_line(&mut line).unwrap();
        assert!(line.ends_with("\r\n"));
        if line == "\r\n" {
            return (stream, size.unwrap());
        }
        if let Some(n) = line.strip_prefix("Content-Length: ") {
            size = Some(n.trim().parse().unwrap());
        }
    }
    panic!("headers");
}

fn request(stream: &mut BufReader<TcpStream>, size: usize) -> Value {
    assert!(size <= 8192);
    let mut data = vec![0; size];
    stream.read_exact(&mut data).unwrap();
    serde_json::from_slice(&data).unwrap()
}

fn respond(stream: &mut BufReader<TcpStream>, body: &str) {
    write!(stream.get_mut(), "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
}

fn serve(site: TcpListener, mode: &'static str) -> Value {
    for method in ["initialize", "notifications/initialized", "tools/list"] {
        let (mut stream, size) = accept(&site);
        let req = request(&mut stream, size);
        assert_eq!(req["method"], method);
        let result = match method {
            "initialize" => json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}}}),
            "tools/list" => json!({"tools":[]}),
            _ => {
                respond(&mut stream, "");
                continue;
            }
        };
        respond(
            &mut stream,
            &json!({"jsonrpc":"2.0","id":req["id"],"result":result}).to_string(),
        );
    }
    let (mut stream, size) = accept(&site);
    if mode == "write" {
        assert!(size > BIG && size < BIG + 8192);
        // Leave the socket unread beyond the client's deadline. Only then
        // count the prefix actually delivered, including BufReader read-ahead.
        thread::sleep(Duration::from_millis(1800));
        let mut prefix = stream.take(size as u64);
        let received = std::io::copy(&mut prefix, &mut std::io::sink()).unwrap();
        assert!(received > 0 && received <= size as u64);
        let (mut cancel, length) = accept(&site);
        let message = request(&mut cancel, length);
        assert_eq!(message["method"], "notifications/cancelled");
        respond(&mut cancel, "");
        return json!({"advertised":size,"received":received,"cancel":true,
            "partial_write":received < size as u64});
    }
    let req = request(&mut stream, size);
    assert_eq!(req["method"], "tools/call");
    let raw = match mode {
        "peer_eof" => SSE,
        "partial" => "HTTP/1.1 200 OK\r\nContent-Length: 64\r\n\r\n{}",
        "bad_chunk" => "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
        _ => unreachable!(),
    };
    stream.get_mut().write_all(raw.as_bytes()).unwrap();
    json!({"reply_bytes":raw.len()})
}

fn observe(mode: &'static str, expected: &str) -> Value {
    let site = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let url = format!("http://{}/mcp", site.local_addr().unwrap());
    let worker = thread::spawn(move || serve(site, mode));
    let config = Config {
        name: "local".into(),
        how: How::Http {
            url,
            headers: Vec::new(),
        },
    };
    let server = Server::start(&config, Duration::from_secs(5)).expect("local handshake");
    let args = if mode == "write" {
        json!({"data":"x".repeat(BIG)})
    } else {
        json!({})
    };
    let budget_ms = if mode == "write" { 1000 } else { 3000 };
    let start = Instant::now();
    let error = server
        .call("measure", args, Duration::from_millis(budget_ms))
        .unwrap_err();
    let elapsed_ms = start.elapsed().as_millis();
    let peer = worker.join().unwrap();
    server.stop();
    assert!(error.contains(expected), "{mode}: {error}");
    if mode == "write" {
        assert!(elapsed_ms >= budget_ms as u128 && elapsed_ms < 1800);
    } else {
        assert!(elapsed_ms < budget_ms as u128 && !error.contains("stopped waiting"));
    }
    json!({"mode":mode,"category":expected,"budget_ms":budget_ms,"elapsed_ms":elapsed_ms,"peer":peer})
}

fn main() {
    let rows = [
        observe("peer_eof", "the server disconnected before giving a result"),
        observe("partial", "disconnected before all content was sent"),
        observe("bad_chunk", "invalid chunk length"),
        observe("write", "stopped waiting"),
    ];
    println!("{}", json!(rows));
}
