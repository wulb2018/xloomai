//! OS1 首批资源（120：OS1R1, OS1R3, OS1R5）与 111 线间调用与队列唤醒（LC1–LC5）测试。

use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_os1r111_{tag}_{}_{n}",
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

struct ControlHost {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Value>,
    events: Vec<Value>,
}

impl ControlHost {
    fn spawn(args: &[&str]) -> Self {
        let mut child = Command::new(bin_path("xhost"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xhost --control");
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let v: Value = serde_json::from_str(&line)
                        .unwrap_or_else(|e| panic!("stdout 非 JSON: {line:?} ({e})"));
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        thread::spawn(move || {
            for _ in BufReader::new(stderr).lines().map_while(Result::ok) {}
        });
        Self {
            child,
            stdin,
            rx,
            events: Vec::new(),
        }
    }

    fn send(&mut self, v: &Value) {
        let s = serde_json::to_string(v).unwrap();
        let stdin = self.stdin.as_mut().unwrap();
        stdin.write_all(s.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
        stdin.flush().unwrap();
    }

    fn wait_event(&mut self, kind: &str, timeout: Duration) -> Value {
        if let Some(idx) = self
            .events
            .iter()
            .position(|e| e.get("event").and_then(|x| x.as_str()) == Some(kind))
        {
            return self.events.remove(idx);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待事件 {kind} 超时");
            let msg = self.rx.recv_timeout(left).expect("wait_event timeout");
            if msg.get("event").and_then(|x| x.as_str()) == Some(kind) {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn wait_reply(&mut self, id: &Value, timeout: Duration) -> Value {
        if let Some(idx) = self
            .events
            .iter()
            .position(|e| e.get("id") == Some(id) && e.get("event").is_none())
        {
            return self.events.remove(idx);
        }
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "等待回答 id={id} 超时");
            let msg = self.rx.recv_timeout(left).expect("wait_reply timeout");
            if msg.get("id") == Some(id) && msg.get("event").is_none() {
                return msg;
            }
            self.events.push(msg);
        }
    }

    fn stop_and_wait(mut self) -> Option<i32> {
        self.send(&json!({"id": "stop", "op": "stop"}));
        let r = self.wait_reply(&json!("stop"), Duration::from_secs(5));
        assert!(r.get("ok").is_some(), "stop 应返回 ok: {r}");
        self.stdin.take();
        self.child.wait().unwrap().code()
    }
}

impl Drop for ControlHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn os1_resources_type_generation_and_replace_isolation() {
    // 本机 HTTP 服务器：支持 2 次流式请求
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv = thread::spawn(move || {
        for i in 0..2 {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            let body = format!("gen-{i}");
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    let dir = temp_dir("os1r");
    let pkg = dir.join("v1");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        format!("pack os1r @1.0.0\nallow net \"127.0.0.1:{port}\"\n"),
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net
use std.text

/// OS1R1/OS1R3/OS1R5: 同线跨种类误关不影响原连接、代际隔离与换线不移交。
strand ResCli @1 {
    need live: net.Live@1
    need sock: net.Socket@1

    /// 开一个 Live 连接，故意用同编号调 sock.close/sock.next（种类不符应无效），再正常读完。
    tool test_kind_and_gen(url: String) -> Result[String, net.NetErr] {
        // 第 1 代连接：打开 -> 用错误种类关闭与读取 -> 原连接仍完好可读 -> 正常关闭
        const o1 = live.open(net.Request.get(url))?
        const fake_sock = net.SocketId(o1.id.value)
        sock.close(fake_sock)
        const wrong_next = match sock.next(fake_sock) {
            err(net.NetErr.closed) => true
            _ => false
        }
        const b1 = live.next(o1.id)?
        const s1 = match b1 {
            some(bs) => text.decode(bs).unwrap_or("bad")
            none => "eof"
        }
        live.close(o1.id)

        // 第 2 代连接复用槽位：旧代编号 o1 仍返回 closed，不能影响第 2 代 o2
        const o2 = live.open(net.Request.get(url))?
        const stale_err = match live.next(o1.id) {
            err(net.NetErr.closed) => true
            _ => false
        }
        live.close(o1.id)
        const b2 = live.next(o2.id)?
        const s2 = match b2 {
            some(bs) => text.decode(bs).unwrap_or("bad")
            none => "eof"
        }
        live.close(o2.id)
        return ok("\{wrong_next}:\{s1}:\{stale_err}:\{s2}:\{o1.id.value}")
    }

    /// 尝试用旧编号读（换线后应为 closed）。
    tool try_old_id(raw_id: I64) -> String {
        return match live.next(net.LiveId(raw_id)) {
            err(net.NetErr.closed) => "closed"
            _ => "other"
        }
    }
}
"#,
    )
    .unwrap();
    let out_v1 = dir.join("out_v1");
    build_x(&pkg, &out_v1);
    let xs_v1 = out_v1.join("os1r.ResCli.xs");

    let mut host = ControlHost::spawn(&[
        "--control",
        "--allow-net",
        &format!("127.0.0.1:{port}"),
        xs_v1.to_str().unwrap(),
    ]);
    host.wait_event("active", Duration::from_secs(5));
    host.wait_event("ready", Duration::from_secs(5));

    host.send(&json!({
        "id": 1, "op": "call", "strand": "os1r.ResCli", "tool": "test_kind_and_gen",
        "args": {"url": format!("http://127.0.0.1:{port}/r")}
    }));
    let r1 = host.wait_reply(&json!(1), Duration::from_secs(5));
    let val = r1["ok"]["ok"].as_str().unwrap_or("");
    assert!(
        val.starts_with("true:gen-0:true:gen-1:"),
        "OS1R1/OS1R3 种类与代际隔离失败: {r1}"
    );
    let old_id: i64 = val.rsplit(':').next().unwrap().parse().unwrap();

    // OS1R5: 换线后旧编号返回 closed
    host.send(&json!({"id": 2, "op": "replace", "images": [xs_v1.to_str().unwrap()]}));
    assert!(host.wait_reply(&json!(2), Duration::from_secs(5)).get("ok").is_some());
    host.send(&json!({"id": 3, "op": "call", "strand": "os1r.ResCli", "tool": "try_old_id", "args": {"raw_id": old_id}}));
    assert_eq!(host.wait_reply(&json!(3), Duration::from_secs(5))["ok"], json!("closed"));

    assert_eq!(host.stop_and_wait(), Some(0));
    srv.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn l111_lc1_to_lc3_strand_queue_sync_async_fifo_cancel_and_drain() {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};
    use x_execution::{CallQueue, QueueError};

    let q = Arc::new(CallQueue::default());
    q.publish();

    // 1. LC1: 队首持有执行权，后面异步 ticket #1 与同步 enter #2 交替排队 -> 严格 FIFO 放行
    let first = q.enter_owned().expect("队首应取得执行权");
    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    let mut ticket1 = q.ticket();
    let waker = Waker::noop();
    let mut cx = Context::from_waker(&waker);
    assert!(
        matches!(Pin::new(&mut ticket1).poll(&mut cx), Poll::Pending),
        "持有人未释放前异步 ticket #1 不应就绪"
    );

    let b_sync = Arc::new(Barrier::new(2));
    let q_s = Arc::clone(&q);
    let ord_s = Arc::clone(&order);
    let bs = Arc::clone(&b_sync);
    let sync_t = thread::spawn(move || {
        bs.wait();
        let turn = q_s.enter().expect("LC1 同步等待者 #2 应成功进入");
        ord_s.lock().unwrap().push("sync-2");
        drop(turn);
    });
    b_sync.wait();
    thread::sleep(Duration::from_millis(30));

    // 释放队首 -> 应先轮到异步 ticket #1
    drop(first);
    let t1_turn = match Pin::new(&mut ticket1).poll(&mut cx) {
        Poll::Ready(Ok(t)) => t,
        other => panic!("LC1 队首释放后应先轮到异步 #1，实际: {:?}", other.is_ready()),
    };
    order.lock().unwrap().push("async-1");
    drop(t1_turn);
    sync_t.join().unwrap();
    assert_eq!(*order.lock().unwrap(), vec!["async-1", "sync-2"]);

    // 2. LC2 & LC3: 持有人占着执行权 + 挂起激活，一个同步等待者在排队，两个线程等 wait_idle；
    //    close() 后同步等待者在持有人释放前立即返回 Err(Unavailable)，
    //    持有人与激活全部结束后两个 wait_idle 等待者全部醒来
    let holder = q.enter_owned().unwrap();
    let act = q.activate().unwrap();

    let sync_exited_before_release = Arc::new(AtomicUsize::new(0));
    let q2 = Arc::clone(&q);
    let flag = Arc::clone(&sync_exited_before_release);
    let t_blocked = thread::spawn(move || {
        let r = q2.enter();
        assert_eq!(r.err(), Some(QueueError::Unavailable), "LC2 关闭后排队同步请求应立即失败");
        flag.store(1, Ordering::SeqCst);
    });
    thread::sleep(Duration::from_millis(30));

    let drained = Arc::new(AtomicUsize::new(0));
    let mut drain_threads = Vec::new();
    for _ in 0..2 {
        let qd = Arc::clone(&q);
        let cnt = Arc::clone(&drained);
        drain_threads.push(thread::spawn(move || {
            qd.wait_idle();
            cnt.fetch_add(1, Ordering::SeqCst);
        }));
    }
    thread::sleep(Duration::from_millis(30));

    q.close();
    t_blocked.join().unwrap();
    assert_eq!(sync_exited_before_release.load(Ordering::SeqCst), 1);
    assert_eq!(drained.load(Ordering::SeqCst), 0, "LC3 持有人与激活未释放前 wait_idle 不得返回");

    drop(holder);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(drained.load(Ordering::SeqCst), 0, "LC3 激活仍在时 wait_idle 不得返回");

    drop(act);
    for dt in drain_threads {
        dt.join().unwrap();
    }
    assert_eq!(drained.load(Ordering::SeqCst), 2, "LC3 所有 wait_idle 等待者都应醒来");
    assert_eq!(q.enter().err(), Some(QueueError::Unavailable), "LC2 关闭后不再接纳新请求");
}
