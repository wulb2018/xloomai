//! I2 测试：膜的变更通知，SDK 部分（NT1–NT8）。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};
use x_membrane::Segment;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn target_debug_dir() -> PathBuf {
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug");
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug")
}

fn membrane_lib_path() -> PathBuf {
    let name = if cfg!(windows) {
        "x_membrane.dll"
    } else {
        "libx_membrane.so"
    };
    let p = target_debug_dir().join(name);
    assert!(
        p.exists(),
        "未找到动态库 {:?}，请先执行 cargo build -p x_membrane_abi",
        p
    );
    p
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_nt_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn unique_name(tag: &str) -> String {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("x_nt_{tag}_{}_{n}", std::process::id())
}

fn python_cmd() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

fn has_tool(bin: &str, arg: &str) -> bool {
    Command::new(bin)
        .arg(arg)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn spawn_helper(mode: &str, seg_name: &str, extra: &str) -> std::process::Child {
    let exe = std::env::current_exe().expect("current_exe");
    Command::new(exe)
        .args(["--exact", "nt_child_helper", "--ignored", "--nocapture"])
        .env("X_NT_HELPER_MODE", mode)
        .env("X_NT_HELPER_SEG", seg_name)
        .env("X_NT_HELPER_EXTRA", extra)
        .spawn()
        .expect("spawn helper")
}

/// 隐藏的子进程入口，用于 NT2（多进程不漏通知）与 NT5（强行结束进程）。
#[test]
#[ignore]
fn nt_child_helper() {
    let mode = match std::env::var("X_NT_HELPER_MODE") {
        Ok(m) => m,
        Err(_) => return,
    };
    let seg_name = std::env::var("X_NT_HELPER_SEG").expect("X_NT_HELPER_SEG");
    let extra = std::env::var("X_NT_HELPER_EXTRA").unwrap_or_default();

    match mode.as_str() {
        // NT2: 等偏移 0 的 u32 序号，收到后把序号写到 ack_offset，直到收到 0xFFFF_FFFF
        "nt2_worker" => {
            let parts: Vec<&str> = extra.split(',').collect();
            let ack_offset: usize = parts[0].parse().unwrap();
            let seg = Segment::open(&seg_name, true).expect("worker open");
            let mut last = [0u8; 4];
            loop {
                let changed = seg
                    .wait(0, &last, Some(Duration::from_secs(10)))
                    .expect("worker wait");
                assert!(changed, "worker wait timed out");
                let mut cur = [0u8; 4];
                seg.read(0, &mut cur).expect("worker read");
                if u32::from_ne_bytes(cur) == u32::MAX {
                    break;
                }
                seg.write(ack_offset, &cur).expect("worker ack");
                last = cur;
            }
        }
        // NT5a: 打开共享区，在偏移 4 写 1 表示已就绪，然后无限等待偏移 0
        "nt5_waiter" => {
            let seg = Segment::open(&seg_name, true).expect("waiter open");
            seg.write(4, &1u32.to_ne_bytes()).unwrap();
            let _ = seg.wait(0, &0u32.to_ne_bytes(), None);
        }
        // NT5b: 持续高频写入偏移 0，等待被父进程强杀
        "nt5_writer" => {
            let seg = Segment::open(&seg_name, true).expect("writer open");
            let mut seq: u32 = 1;
            loop {
                let _ = seg.write(0, &seq.to_ne_bytes());
                seq = seq.wrapping_add(1);
                if seq == 0 {
                    seq = 1;
                }
            }
        }
        other => panic!("unknown helper mode: {other}"),
    }
}

// --- NT1: 基本规则 ---

#[test]
fn i2_nt1_basic_wait_rules() {
    let name = unique_name("nt1");
    let seg = Arc::new(Segment::create(&name, 16).unwrap());

    // 1. 长度为 0、越界都报错
    assert!(seg.wait(0, &[], Some(Duration::from_millis(10))).is_err());
    assert!(seg.wait(16, &[0], Some(Duration::from_millis(10))).is_err());
    assert!(seg.wait(15, &[0, 0], Some(Duration::from_millis(10))).is_err());
    assert!(
        seg.wait(usize::MAX, &[0], Some(Duration::from_millis(10)))
            .is_err()
    );

    // 2. 开始时已经不同，立刻返回 true
    seg.write(0, &42u32.to_ne_bytes()).unwrap();
    let t0 = Instant::now();
    let changed = seg
        .wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(5)))
        .unwrap();
    assert!(changed);
    assert!(
        t0.elapsed() < Duration::from_millis(200),
        "已经不同应立刻返回，实际耗时 {:?}",
        t0.elapsed()
    );

    // 3. 时限为 0 时只看一眼
    let t0 = Instant::now();
    assert!(!seg.wait(0, &42u32.to_ne_bytes(), Some(Duration::ZERO)).unwrap());
    assert!(t0.elapsed() < Duration::from_millis(100));
    assert!(seg.wait(0, &0u32.to_ne_bytes(), Some(Duration::ZERO)).unwrap());

    // 4. 超时返回 false，不早于给定时间
    let timeout = Duration::from_millis(150);
    let t0 = Instant::now();
    let changed = seg.wait(0, &42u32.to_ne_bytes(), Some(timeout)).unwrap();
    let elapsed = t0.elapsed();
    assert!(!changed, "未变化应超时返回 false");
    assert!(
        elapsed >= timeout,
        "超时不应早于给定时间 {timeout:?}，实际 {elapsed:?}"
    );

    // 5. 写入同样的值不算变化，同一块里别的偏移变了也继续等
    let seg_w = Arc::clone(&seg);
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        seg_w.write(0, &42u32.to_ne_bytes()).unwrap(); // 相同的值
        thread::sleep(Duration::from_millis(40));
        seg_w.write(8, &99u32.to_ne_bytes()).unwrap(); // 别的偏移
    });
    let t0 = Instant::now();
    let changed = seg
        .wait(0, &42u32.to_ne_bytes(), Some(Duration::from_millis(180)))
        .unwrap();
    writer.join().unwrap();
    assert!(!changed, "写相同值或写别的偏移不应触发唤醒返回 true");
    assert!(t0.elapsed() >= Duration::from_millis(180));

    // 6. 相同就等，写入新值后立刻返回 true
    let seg_w = Arc::clone(&seg);
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(50));
        seg_w.write(0, &43u32.to_ne_bytes()).unwrap();
    });
    let t0 = Instant::now();
    let changed = seg
        .wait(0, &42u32.to_ne_bytes(), Some(Duration::from_secs(5)))
        .unwrap();
    writer.join().unwrap();
    assert!(changed);
    assert!(
        t0.elapsed() < Duration::from_millis(450),
        "写入后应及时唤醒，耗时 {:?}",
        t0.elapsed()
    );
}

// --- NT2: 不漏通知 ---

#[test]
fn i2_nt2_no_missed_notifications_multiprocess_and_burst() {
    // 1. 三个进程各等同一个序号并写回应答，做 2000 轮，每轮不超过半秒
    let name = unique_name("nt2_mp");
    let seg = Segment::create(&name, 16).unwrap();

    let mut c1 = spawn_helper("nt2_worker", &name, "4");
    let mut c2 = spawn_helper("nt2_worker", &name, "8");
    let mut c3 = spawn_helper("nt2_worker", &name, "12");

    // 预热第 1 轮（允许子进程启动时间）
    seg.write(0, &1u32.to_ne_bytes()).unwrap();
    for off in [4usize, 8, 12] {
        assert!(
            seg.wait(off, &0u32.to_ne_bytes(), Some(Duration::from_secs(10)))
                .unwrap(),
            "worker {off} 未响应预热轮"
        );
    }

    let rounds: u32 = 2000;
    let mut max_round = Duration::ZERO;
    let mut slow_rounds = 0u32;
    for seq in 2..=rounds {
        let prev = (seq - 1).to_ne_bytes();
        let cur = seq.to_ne_bytes();
        let t0 = Instant::now();
        seg.write(0, &cur).unwrap();
        for off in [4usize, 8, 12] {
            let ok = seg
                .wait(off, &prev, Some(Duration::from_secs(5)))
                .unwrap();
            assert!(ok, "第 {seq} 轮等待 worker {off} 超时");
            let mut got = [0u8; 4];
            seg.read(off, &mut got).unwrap();
            assert_eq!(got, cur);
        }
        let dt = t0.elapsed();
        if dt > max_round {
            max_round = dt;
        }
        if dt > Duration::from_millis(500) {
            slow_rounds += 1;
        }
    }
    seg.write(0, &u32::MAX.to_ne_bytes()).unwrap();
    for c in [&mut c1, &mut c2, &mut c3] {
        let st = c.wait().unwrap();
        assert!(st.success(), "nt2 worker 异常退出: {st}");
    }
    assert_eq!(
        slow_rounds, 0,
        "NT2 存在超过 500ms 的轮次（共 {slow_rounds} 轮，最大 {max_round:?}），疑似漏通知"
    );

    // 2. 不等应答的连续写入，等待方最后读到最后一个值
    let burst_name = unique_name("nt2_burst");
    let burst = Arc::new(Segment::create(&burst_name, 8).unwrap());
    let reader = Arc::new(Segment::open(&burst_name, false).unwrap());
    let ready = Arc::new(Barrier::new(2));
    let ready_r = Arc::clone(&ready);
    let reader_t = thread::spawn(move || {
        ready_r.wait();
        let mut last = 0u32;
        while last < 1000 {
            let ok = reader
                .wait(0, &last.to_ne_bytes(), Some(Duration::from_secs(5)))
                .unwrap();
            assert!(ok, "连续写入等待超时，停在 {last}");
            let mut buf = [0u8; 4];
            reader.read(0, &mut buf).unwrap();
            let v = u32::from_ne_bytes(buf);
            assert!(v > last, "序号应单调增大: {last} -> {v}");
            last = v;
        }
        last
    });
    ready.wait();
    for seq in 1u32..=1000 {
        burst.write(0, &seq.to_ne_bytes()).unwrap();
    }
    let final_val = reader_t.join().unwrap();
    assert_eq!(final_val, 1000);
}

// --- NT3: 谁能等、谁能通知 ---

#[cfg(windows)]
unsafe fn direct_write_u32(name: &str, offset: usize, val: u32) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    extern "system" {
        fn OpenFileMappingW(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            lp_name: *const u16,
        ) -> *mut std::ffi::c_void;
        fn MapViewOfFile(
            h_file_mapping_object: *mut std::ffi::c_void,
            dw_desired_access: u32,
            dw_file_offset_high: u32,
            dw_file_offset_low: u32,
            dw_number_of_bytes_to_map: usize,
        ) -> *mut u8;
        fn UnmapViewOfFile(lp_base_address: *const u8) -> i32;
        fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
    }
    const FILE_MAP_WRITE: u32 = 0x0002;
    let wide: Vec<u16> = OsStr::new(&format!("Local\\{name}"))
        .encode_wide()
        .chain(Some(0))
        .collect();
    let h = OpenFileMappingW(FILE_MAP_WRITE, 0, wide.as_ptr());
    assert!(!h.is_null(), "OpenFileMappingW failed for Local\\{name}");
    let p = MapViewOfFile(h, FILE_MAP_WRITE, 0, 0, 0);
    assert!(!p.is_null(), "MapViewOfFile failed");
    std::ptr::copy_nonoverlapping(val.to_ne_bytes().as_ptr(), p.add(offset), 4);
    UnmapViewOfFile(p);
    CloseHandle(h);
}

#[cfg(target_os = "linux")]
unsafe fn direct_write_u32(name: &str, offset: usize, val: u32) {
    use std::os::unix::fs::FileExt;
    extern "C" {
        fn geteuid() -> u32;
    }
    let uid = geteuid();
    let path = format!("/dev/shm/xmem2.{uid}.{name}");
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap_or_else(|e| panic!("open {path} failed: {e}"));
    f.write_all_at(&val.to_ne_bytes(), offset as u64).unwrap();
}

#[test]
fn i2_nt3_readonly_replace_and_direct_mapping_notify() {
    let name = unique_name("nt3");
    let rw = Arc::new(Segment::create(&name, 16).unwrap());
    let ro = Arc::new(Segment::open(&name, false).unwrap());

    // 只读句柄不能 notify
    assert!(ro.notify().is_err(), "只读句柄不应允许 notify");

    // 1. write 唤醒只读句柄
    let ro1 = Arc::clone(&ro);
    let t = thread::spawn(move || {
        let t0 = Instant::now();
        let ok = ro1
            .wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(5)))
            .unwrap();
        (ok, t0.elapsed())
    });
    thread::sleep(Duration::from_millis(50));
    rw.write(0, &1u32.to_ne_bytes()).unwrap();
    let (ok, dt) = t.join().unwrap();
    assert!(ok && dt < Duration::from_millis(450), "write 唤醒过慢: {dt:?}");

    // 2. replace 唤醒只读句柄
    let ro2 = Arc::clone(&ro);
    let t = thread::spawn(move || {
        let t0 = Instant::now();
        let ok = ro2
            .wait(0, &1u32.to_ne_bytes(), Some(Duration::from_secs(5)))
            .unwrap();
        (ok, t0.elapsed())
    });
    thread::sleep(Duration::from_millis(50));
    rw.replace(0, &2u32.to_ne_bytes(), Some(&1u32.to_ne_bytes()))
        .unwrap();
    let (ok, dt) = t.join().unwrap();
    assert!(
        ok && dt < Duration::from_millis(450),
        "replace 唤醒过慢: {dt:?}"
    );

    // 3. 绕过 SDK 直接写内存 + notify -> 马上醒
    let ro3 = Arc::clone(&ro);
    let t = thread::spawn(move || {
        let ok = ro3
            .wait(0, &2u32.to_ne_bytes(), Some(Duration::from_secs(5)))
            .unwrap();
        (ok, Instant::now())
    });
    thread::sleep(Duration::from_millis(60));
    let t_write = Instant::now();
    unsafe { direct_write_u32(&name, 0, 3) };
    rw.notify().unwrap();
    let (ok, t_wake) = t.join().unwrap();
    let latency = t_wake.saturating_duration_since(t_write);
    assert!(
        ok && latency < Duration::from_millis(400),
        "直接写 + notify 应马上醒，实际延迟 {latency:?}"
    );

    // 4. 绕过 SDK 直接写内存但不调用 notify -> 约 1 秒内醒（兜底轮询）
    let ro4 = Arc::clone(&ro);
    let t = thread::spawn(move || {
        let ok = ro4
            .wait(0, &3u32.to_ne_bytes(), Some(Duration::from_secs(5)))
            .unwrap();
        (ok, Instant::now())
    });
    thread::sleep(Duration::from_millis(60));
    let t_write = Instant::now();
    unsafe { direct_write_u32(&name, 0, 4) };
    let (ok, t_wake) = t.join().unwrap();
    let latency = t_wake.saturating_duration_since(t_write);
    assert!(
        ok && latency < Duration::from_secs(2),
        "直接写不调 notify 应在约 1 秒内醒，实际延迟 {latency:?}"
    );
}

// --- NT4: 取消和关闭 ---

#[test]
fn i2_nt4_cancel_waits_and_sdk_close() {
    let name = unique_name("nt4");
    let seg1 = Arc::new(Segment::create(&name, 16).unwrap());
    let seg2 = Arc::new(Segment::open(&name, true).unwrap());

    // 线程 A 在 seg1 上等，同时线程 B 在同一个 seg1 上读写不受阻塞
    let s1_wait = Arc::clone(&seg1);
    let waiter1 = thread::spawn(move || {
        s1_wait.wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(10)))
    });

    // 另一个句柄 seg2 也在等，不应受 seg1.cancel_waits() 影响
    let s2_wait = Arc::clone(&seg2);
    let waiter2 = thread::spawn(move || {
        s2_wait.wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(10)))
    });

    thread::sleep(Duration::from_millis(80));

    // 同句柄并发读写（偏移 8）
    seg1.write(8, &0x1234_5678u32.to_ne_bytes()).unwrap();
    let mut buf = [0u8; 4];
    seg1.read(8, &mut buf).unwrap();
    assert_eq!(u32::from_ne_bytes(buf), 0x1234_5678);

    // 取消 seg1 上的等待
    let t_cancel = Instant::now();
    seg1.cancel_waits();
    let r1 = waiter1.join().unwrap();
    assert!(r1.is_err(), "cancel_waits 后正在等的线程应马上报错");
    assert!(
        t_cancel.elapsed() < Duration::from_millis(400),
        "cancel_waits 唤醒过慢: {:?}",
        t_cancel.elapsed()
    );

    // 以后的 wait 也马上报错
    assert!(
        seg1.wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(1)))
            .is_err()
    );
    // 读写照常
    seg1.write(8, &0xCAFE_BABEu32.to_ne_bytes()).unwrap();
    seg1.read(8, &mut buf).unwrap();
    assert_eq!(u32::from_ne_bytes(buf), 0xCAFE_BABE);

    // 写入偏移 0，验证 seg2 仍然正常等待并被唤醒
    seg1.write(0, &7u32.to_ne_bytes()).unwrap();
    assert_eq!(waiter2.join().unwrap().unwrap(), true);

    // Python close 叫回正在等的线程并正常释放
    let lib = membrane_lib_path();
    let py_dir = workspace_root().join("membrane").join("python");
    let py_seg_name = unique_name("nt4_py");
    let py_script = format!(
        r#"
import threading, time
from xmembrane import Segment

s = Segment.create({py_seg_name:?}, 16)
err = []
def worker():
    try:
        s.wait(0, b'\x00\x00\x00\x00', timeout=10)
    except OSError as e:
        err.append(str(e))

t = threading.Thread(target=worker)
t.start()
time.sleep(0.1)
t0 = time.monotonic()
s.close()
t.join(timeout=2)
assert not t.is_alive(), "wait thread still alive"
assert len(err) == 1, f"expected OSError, got {{err}}"
assert time.monotonic() - t0 < 1.0, "close took too long"
print("PY_CLOSE_OK")
"#
    );
    let out = Command::new(python_cmd())
        .arg("-c")
        .arg(&py_script)
        .env("PYTHONPATH", &py_dir)
        .env("X_MEMBRANE_LIB", &lib)
        .output()
        .expect("run python");
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("PY_CLOSE_OK"),
        "Python close 测试失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // Go Close 叫回正在等的 goroutine 并正常释放（如果安装了 go）
    if has_tool("go", "version") {
        let dir = temp_dir("nt4_go");
        let go_mod_dir = workspace_root().join("membrane").join("go");
        let go_src = format!(
            r#"package main

import (
	"fmt"
	"time"
	membrane "xloomai.com/membrane"
)

func main() {{
	s, err := membrane.Create({name:?}, 16)
	if err != nil {{
		panic(err)
	}}
	done := make(chan error, 1)
	go func() {{
		_, werr := s.Wait(0, []byte{{0, 0, 0, 0}}, 10*time.Second)
		done <- werr
	}}()
	time.Sleep(100 * time.Millisecond)
	t0 := time.Now()
	if err := s.Close(); err != nil {{
		panic(err)
	}}
	werr := <-done
	if werr == nil {{
		panic("expected wait error after Close")
	}}
	if time.Since(t0) > time.Second {{
		panic("Close took too long")
	}}
	fmt.Println("GO_CLOSE_OK")
}}
"#,
            name = unique_name("nt4_go")
        );
        let go_mod = format!(
            "module nt4test\n\ngo 1.21\n\nrequire xloomai.com/membrane v0.0.0\n\nreplace xloomai.com/membrane => {}\n",
            go_mod_dir.to_string_lossy().replace('\\', "/")
        );
        fs::write(dir.join("go.mod"), go_mod).unwrap();
        fs::write(dir.join("main.go"), go_src).unwrap();

        let lib_dir = target_debug_dir();
        let mut cmd = Command::new("go");
        cmd.current_dir(&dir)
            .args(["run", "."])
            .env("CGO_ENABLED", "1")
            .env("CGO_LDFLAGS", format!("-L{}", lib_dir.to_string_lossy().replace('\\', "/")));
        if cfg!(windows) {
            let path = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{};{path}", lib_dir.display()));
        } else {
            let ld = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            cmd.env("LD_LIBRARY_PATH", format!("{}:{ld}", lib_dir.display()));
        }
        let out = cmd.output().expect("run go");
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("GO_CLOSE_OK"),
            "Go Close 测试失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

// --- NT5: 进程被强行结束 ---

#[test]
fn i2_nt5_killed_waiters_and_killed_writer_recovery() {
    // 1. 反复强行结束正在等的进程，超过 64 次（这里做 68 次）以后，新等待仍能登记并被叫醒
    let name = unique_name("nt5_wait");
    let seg = Arc::new(Segment::create(&name, 16).unwrap());

    for round in 0..68 {
        seg.write(4, &0u32.to_ne_bytes()).unwrap();
        let mut child = spawn_helper("nt5_waiter", &name, "");
        // 等子进程进入就绪（写了偏移 4 = 1）
        let ready = seg
            .wait(4, &0u32.to_ne_bytes(), Some(Duration::from_secs(5)))
            .unwrap();
        assert!(ready, "第 {round} 轮等待子进程就绪超时");
        // 留极短时间让子进程完成 listen 登记，然后强杀
        thread::sleep(Duration::from_millis(10));
        let _ = child.kill();
        let _ = child.wait();
    }

    // 之后新的等待应能正常登记并被写入叫醒
    let seg_r = Arc::new(Segment::open(&name, false).unwrap());
    let t = thread::spawn(move || {
        let t0 = Instant::now();
        let ok = seg_r
            .wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(5)))
            .unwrap();
        (ok, t0.elapsed())
    });
    thread::sleep(Duration::from_millis(50));
    seg.write(0, &99u32.to_ne_bytes()).unwrap();
    let (ok, dt) = t.join().unwrap();
    assert!(
        ok && dt < Duration::from_millis(450),
        "强杀 68 个等待进程后，新等待应正常登记并迅速唤醒，实际 {dt:?}"
    );

    // 2. 强行结束正在写的进程，等待的一方不卡住，最多报一次异常中断，再读写就正常
    let wname = unique_name("nt5_write");
    let wseg = Arc::new(Segment::create(&wname, 16).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let stop_r = Arc::clone(&stop);
    let rseg = Arc::new(Segment::open(&wname, false).unwrap());
    let reader = thread::spawn(move || {
        let mut last = [0u8; 4];
        let mut errs = 0usize;
        while !stop_r.load(Ordering::Relaxed) {
            match rseg.wait(0, &last, Some(Duration::from_millis(100))) {
                Ok(true) => {
                    let _ = rseg.read(0, &mut last);
                }
                Ok(false) => {}
                Err(_) => {
                    errs += 1;
                }
            }
        }
        errs
    });

    for _ in 0..8 {
        let mut child = spawn_helper("nt5_writer", &wname, "");
        thread::sleep(Duration::from_millis(25));
        let _ = child.kill();
        let _ = child.wait();
    }
    stop.store(true, Ordering::Relaxed);
    let errs = reader.join().unwrap();
    assert!(errs <= 8, "异常中断次数过多: {errs}");

    // 再读写恢复正常（允许紧接在强杀后的第一次遇到一次恢复/报错，之后必须成功）
    let _ = wseg.write(0, &12345u32.to_ne_bytes());
    wseg.write(0, &54321u32.to_ne_bytes())
        .expect("强杀写进程后再次写入应恢复正常");
    let mut got = [0u8; 4];
    wseg.read(0, &mut got)
        .expect("强杀写进程后读取应恢复正常");
    assert_eq!(u32::from_ne_bytes(got), 54321);
}

// --- NT6: 数量上限 ---

#[test]
fn i2_nt6_waiter_capacity_limit() {
    let name = unique_name("nt6");
    let seg = Arc::new(Segment::create(&name, 16).unwrap());

    let total = 70usize;
    let started = Arc::new(AtomicUsize::new(0));
    let failed_early = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(total);

    for _ in 0..total {
        let s = Arc::new(Segment::open(&name, false).unwrap());
        let st = Arc::clone(&started);
        let fe = Arc::clone(&failed_early);
        handles.push(thread::spawn(move || {
            st.fetch_add(1, Ordering::SeqCst);
            let res = s.wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(5)));
            if res.is_err() {
                fe.fetch_add(1, Ordering::SeqCst);
            }
            res
        }));
    }

    // 等所有线程启动并进入等待或立即失败
    let deadline = Instant::now() + Duration::from_secs(3);
    while started.load(Ordering::SeqCst) < total && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(250));

    if cfg!(windows) {
        assert_eq!(
            failed_early.load(Ordering::SeqCst),
            6,
            "Windows 上 70 个同时等待应有 6 个超出 64 上限立即报错"
        );
    } else {
        assert_eq!(
            failed_early.load(Ordering::SeqCst),
            0,
            "Linux 上 70 个同时等待不应报错"
        );
    }

    // 写一次，所有正在等的都醒
    seg.write(0, &1u32.to_ne_bytes()).unwrap();

    let mut woken = 0usize;
    let mut errors = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(true) => woken += 1,
            Ok(false) => panic!("等待线程超时未醒"),
            Err(_) => errors += 1,
        }
    }
    if cfg!(windows) {
        assert_eq!(woken, 64, "Windows 应唤醒 64 个等待者");
        assert_eq!(errors, 6, "Windows 应有 6 个超限报错");
    } else {
        assert_eq!(woken, 70, "Linux 应唤醒全部 70 个等待者");
        assert_eq!(errors, 0);
    }

    // 释放之后又能重新登记并唤醒
    let s2 = Arc::new(Segment::open(&name, false).unwrap());
    let t = thread::spawn(move || {
        s2.wait(0, &1u32.to_ne_bytes(), Some(Duration::from_secs(5)))
    });
    thread::sleep(Duration::from_millis(50));
    seg.write(0, &2u32.to_ne_bytes()).unwrap();
    assert_eq!(t.join().unwrap().unwrap(), true);
}

// --- NT7: 三种语言 ---

fn compile_c_helper(dir: &Path, c_src: &str, out_name: &str) -> PathBuf {
    let c_path = dir.join(format!("{out_name}.c"));
    let exe_path = dir.join(format!("{out_name}{}", std::env::consts::EXE_SUFFIX));
    fs::write(&c_path, c_src).unwrap();
    let inc = workspace_root().join("membrane").join("include");
    let lib_dir = target_debug_dir();
    let mut cmd = Command::new("gcc");
    cmd.arg(format!("-I{}", inc.display())).arg(&c_path);
    if cfg!(windows) {
        cmd.arg(lib_dir.join("x_membrane.dll"));
    } else {
        cmd.arg(format!("-L{}", lib_dir.display()))
            .arg("-lx_membrane")
            .arg(format!("-Wl,-rpath,{}", lib_dir.display()));
    }
    cmd.arg("-o").arg(&exe_path);
    let out = cmd.output().expect("run gcc");
    assert!(
        out.status.success(),
        "gcc 编译失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    exe_path
}

#[test]
fn i2_nt7_c_go_python_interop_and_ctrl_c() {
    let lib = membrane_lib_path();
    let lib_dir = target_debug_dir();
    let py_dir = workspace_root().join("membrane").join("python");
    let dir = temp_dir("nt7");

    // 1. C xm_wait 返回 1 / 0 / -1，句柄为空、缓冲为空返回 -1
    let c_check = compile_c_helper(
        &dir,
        r#"
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include "x_membrane.h"

int main(int argc, char **argv) {
    const char *name = argv[1];
    uint32_t zero = 0, one = 1;
    if (xm_wait(NULL, 0, &zero, 4, 10) != -1) { fprintf(stderr, "null handle\n"); return 2; }
    xm_segment *s = xm_create(name, 16);
    if (!s) { fprintf(stderr, "create failed: %s\n", xm_error()); return 3; }
    if (xm_wait(s, 0, NULL, 4, 10) != -1) { fprintf(stderr, "null buf\n"); return 4; }
    if (xm_wait(s, 0, &zero, 0, 10) != -1) { fprintf(stderr, "zero len\n"); return 5; }
    // 超时 -> 0
    if (xm_wait(s, 0, &zero, 4, 60) != 0) { fprintf(stderr, "expected timeout 0\n"); return 6; }
    // 写入后立刻返回 1
    if (xm_write(s, 0, &one, 4) != 0) { fprintf(stderr, "write failed\n"); return 7; }
    if (xm_wait(s, 0, &zero, 4, 1000) != 1) { fprintf(stderr, "expected changed 1\n"); return 8; }
    xm_close(s);
    printf("C_API_OK\n");
    return 0;
}
"#,
        "c_api_check",
    );
    let mut cmd = Command::new(&c_check);
    cmd.arg(unique_name("nt7_capi"));
    if cfg!(windows) {
        let path = std::env::var("PATH").unwrap_or_default();
        cmd.env("PATH", format!("{};{path}", lib_dir.display()));
    }
    let out = cmd.output().expect("run c_api_check");
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("C_API_OK"),
        "C xm_wait API 检查失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. C <-> Python 双向写入和等待
    let c_pong = compile_c_helper(
        &dir,
        r#"
#include <stdio.h>
#include <stdint.h>
#include "x_membrane.h"

int main(int argc, char **argv) {
    xm_segment *s = xm_open(argv[1], 1);
    if (!s) { fprintf(stderr, "open: %s\n", xm_error()); return 2; }
    uint32_t old = 0, val = 0;
    for (int i = 0; i < 5; i++) {
        int r = xm_wait(s, 0, &old, 4, 5000);
        if (r != 1) { fprintf(stderr, "wait %d got %d\n", i, r); return 3; }
        xm_read(s, 0, &val, 4);
        uint32_t reply = val + 100;
        xm_write(s, 4, &reply, 4);
        old = val;
    }
    xm_close(s);
    return 0;
}
"#,
        "c_pong",
    );
    let cp_name = unique_name("nt7_cp");
    let _holder = Segment::create(&cp_name, 16).unwrap();
    let mut c_child = Command::new(&c_pong);
    c_child.arg(&cp_name);
    if cfg!(windows) {
        let path = std::env::var("PATH").unwrap_or_default();
        c_child.env("PATH", format!("{};{path}", lib_dir.display()));
    }
    let mut c_proc = c_child.spawn().expect("spawn c_pong");

    let py_ping = format!(
        r#"
import struct
from xmembrane import Segment
with Segment.open({cp_name:?}, writable=True) as s:
    last = struct.pack('<I', 0)
    for i in range(1, 6):
        s.put(0, '<I', i)
        assert s.wait(4, last, timeout=5), f"round {{i}} timeout"
        (reply,) = s.get(4, '<I')
        assert reply == i + 100, f"got {{reply}}"
        last = struct.pack('<I', reply)
print("C_PY_OK")
"#
    );
    let out = Command::new(python_cmd())
        .arg("-c")
        .arg(&py_ping)
        .env("PYTHONPATH", &py_dir)
        .env("X_MEMBRANE_LIB", &lib)
        .output()
        .expect("run py_ping");
    let c_st = c_proc.wait().unwrap();
    assert!(
        c_st.success()
            && out.status.success()
            && String::from_utf8_lossy(&out.stdout).contains("C_PY_OK"),
        "C <-> Python 互通失败:\nc_status={c_st}\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // 3. Go <-> C 和 Go <-> Python（当环境有 Go 时）
    if has_tool("go", "version") {
        let go_mod_dir = workspace_root().join("membrane").join("go");
        let go_dir = dir.join("go_interop");
        fs::create_dir_all(&go_dir).unwrap();
        let go_mod = format!(
            "module nt7go\n\ngo 1.21\n\nrequire xloomai.com/membrane v0.0.0\n\nreplace xloomai.com/membrane => {}\n",
            go_mod_dir.to_string_lossy().replace('\\', "/")
        );
        fs::write(go_dir.join("go.mod"), go_mod).unwrap();
        fs::write(
            go_dir.join("main.go"),
            r#"package main

import (
	"encoding/binary"
	"fmt"
	"os"
	"time"
	membrane "xloomai.com/membrane"
)

func main() {
	s, err := membrane.Open(os.Args[1], true)
	if err != nil {
		panic(err)
	}
	defer s.Close()
	var old [4]byte
	for i := uint32(1); i <= 5; i++ {
		var cur [4]byte
		binary.LittleEndian.PutUint32(cur[:], i)
		if err := s.Write(0, cur[:]); err != nil {
			panic(err)
		}
		ok, err := s.Wait(4, old[:], 5*time.Second)
		if err != nil || !ok {
			panic(fmt.Sprintf("wait failed: ok=%v err=%v", ok, err))
		}
		if err := s.Read(4, old[:]); err != nil {
			panic(err)
		}
		got := binary.LittleEndian.Uint32(old[:])
		if got != i+100 {
			panic(fmt.Sprintf("got %d want %d", got, i+100))
		}
	}
	fmt.Println("GO_PING_OK")
}
"#,
        )
        .unwrap();

        // 先编译 Go 程序，避免 cgo 编译时间算进等待超时
        let go_exe = go_dir.join(format!("go_ping{}", std::env::consts::EXE_SUFFIX));
        let mut gbuild = Command::new("go");
        gbuild
            .current_dir(&go_dir)
            .args(["build", "-o"])
            .arg(&go_exe)
            .arg(".")
            .env("CGO_ENABLED", "1")
            .env(
                "CGO_LDFLAGS",
                format!("-L{}", lib_dir.to_string_lossy().replace('\\', "/")),
            );
        let bout = gbuild.output().expect("go build");
        assert!(
            bout.status.success(),
            "go build 失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&bout.stdout),
            String::from_utf8_lossy(&bout.stderr)
        );

        // Go <-> C
        let gc_name = unique_name("nt7_gc");
        let _holder_gc = Segment::create(&gc_name, 16).unwrap();
        let mut c_child = Command::new(&c_pong);
        c_child.arg(&gc_name);
        if cfg!(windows) {
            let path = std::env::var("PATH").unwrap_or_default();
            c_child.env("PATH", format!("{};{path}", lib_dir.display()));
        }
        let mut c_proc = c_child.spawn().expect("spawn c_pong for go");

        let mut gcmd = Command::new(&go_exe);
        gcmd.arg(&gc_name);
        if cfg!(windows) {
            let path = std::env::var("PATH").unwrap_or_default();
            gcmd.env("PATH", format!("{};{path}", lib_dir.display()));
        } else {
            let ld = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            gcmd.env("LD_LIBRARY_PATH", format!("{}:{ld}", lib_dir.display()));
        }
        let gout = gcmd.output().expect("run go_ping");
        let cst = c_proc.wait().unwrap();
        assert!(
            cst.success()
                && gout.status.success()
                && String::from_utf8_lossy(&gout.stdout).contains("GO_PING_OK"),
            "Go <-> C 互通失败:\nc={cst}\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&gout.stdout),
            String::from_utf8_lossy(&gout.stderr)
        );

        // Go <-> Python
        let gp_name = unique_name("nt7_gp");
        let _holder_gp = Segment::create(&gp_name, 16).unwrap();
        let py_pong = format!(
            r#"
import struct
from xmembrane import Segment
with Segment.open({gp_name:?}, writable=True) as s:
    old = struct.pack('<I', 0)
    for _ in range(5):
        assert s.wait(0, old, timeout=5)
        (v,) = s.get(0, '<I')
        s.put(4, '<I', v + 100)
        old = struct.pack('<I', v)
"#
        );
        let mut py_proc = Command::new(python_cmd())
            .arg("-c")
            .arg(&py_pong)
            .env("PYTHONPATH", &py_dir)
            .env("X_MEMBRANE_LIB", &lib)
            .spawn()
            .expect("spawn py_pong");

        let mut gcmd2 = Command::new(&go_exe);
        gcmd2.arg(&gp_name);
        if cfg!(windows) {
            let path = std::env::var("PATH").unwrap_or_default();
            gcmd2.env("PATH", format!("{};{path}", lib_dir.display()));
        } else {
            let ld = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            gcmd2.env("LD_LIBRARY_PATH", format!("{}:{ld}", lib_dir.display()));
        }
        let gout2 = gcmd2.output().expect("run go_ping gp");
        let pyst = py_proc.wait().unwrap();
        assert!(
            pyst.success()
                && gout2.status.success()
                && String::from_utf8_lossy(&gout2.stdout).contains("GO_PING_OK"),
            "Go <-> Python 互通失败:\npy={pyst}\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&gout2.stdout),
            String::from_utf8_lossy(&gout2.stderr)
        );
    }

    // 4. Python 主线程无限等待时 Ctrl+C（SIGINT / KeyboardInterrupt）能打断
    let ctrl_name = unique_name("nt7_ctrlc");
    let py_ctrl = format!(
        r#"
import _thread, threading, time
from xmembrane import Segment

def send_ctrl_c():
    time.sleep(0.15)
    _thread.interrupt_main()

threading.Thread(target=send_ctrl_c, daemon=True).start()
t0 = time.monotonic()
with Segment.create({ctrl_name:?}, 16) as s:
    try:
        s.wait(0, b'\x00\x00\x00\x00', timeout=None)
        raise SystemExit("wait returned without KeyboardInterrupt")
    except KeyboardInterrupt:
        dt = time.monotonic() - t0
        assert dt < 2.0, f"Ctrl+C took too long: {{dt}}"
        print("CTRL_C_OK")
"#
    );
    let out = Command::new(python_cmd())
        .arg("-c")
        .arg(&py_ctrl)
        .env("PYTHONPATH", &py_dir)
        .env("X_MEMBRANE_LIB", &lib)
        .output()
        .expect("run python ctrl-c");
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("CTRL_C_OK"),
        "Python Ctrl+C 打断测试失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- NT8: 格式和生命周期 ---

#[test]
fn i2_nt8_reserved_prefix_concurrent_create_and_linux_lifecycle() {
    // 1. xloom.wake. 前缀被拒绝
    for bad in ["xloom.wake.foo", "Local\\xloom.wake.foo", "xloom.wake."] {
        assert!(Segment::create(bad, 16).is_err(), "应拒绝创建 {bad}");
        assert!(Segment::open(bad, false).is_err(), "应拒绝打开 {bad}");
    }

    // 2. 同时创建同名共享区，只有一个成功；并发打开不会看到写了一半的说明
    for round in 0..10 {
        let name = unique_name(&format!("nt8_race_{round}"));
        let barrier = Arc::new(Barrier::new(12));
        let creators_done = Arc::new(Barrier::new(8));
        let created = Arc::new(AtomicUsize::new(0));
        let mut threads = Vec::new();

        for _ in 0..8 {
            let b = Arc::clone(&barrier);
            let cd = Arc::clone(&creators_done);
            let c = Arc::clone(&created);
            let n = name.clone();
            threads.push(thread::spawn(move || {
                b.wait();
                let res = Segment::create(&n, 64);
                if res.is_ok() {
                    c.fetch_add(1, Ordering::SeqCst);
                }
                // 等所有 8 个创建线程都试过之后再关闭，避免早关被慢线程合法抢注
                cd.wait();
                if let Ok(seg) = res {
                    thread::sleep(Duration::from_millis(10));
                    drop(seg);
                }
            }));
        }
        for _ in 0..4 {
            let b = Arc::clone(&barrier);
            let n = name.clone();
            threads.push(thread::spawn(move || {
                b.wait();
                for _ in 0..20 {
                    if let Ok(seg) = Segment::open(&n, false) {
                        assert_eq!(seg.size(), 64, "并发打开不应看到错误容量");
                        let mut buf = [0xFFu8; 64];
                        seg.read(0, &mut buf).unwrap();
                        assert!(buf.iter().all(|&x| x == 0), "并发打开不应看到未清零数据");
                        break;
                    }
                    thread::yield_now();
                }
            }));
        }
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(
            created.load(Ordering::SeqCst),
            1,
            "并发创建同名共享区应恰好只有一个成功"
        );
    }

    // 3. Linux: 创建者关闭后名字消失、无残留文件；已打开的双方仍可互相等待和通知
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn geteuid() -> u32;
        }
        let name = unique_name("nt8_linux");
        let creator = Segment::create(&name, 16).unwrap();
        let a = Arc::new(Segment::open(&name, true).unwrap());
        let b = Arc::new(Segment::open(&name, true).unwrap());
        drop(creator);

        let uid = unsafe { geteuid() };
        let shm_path = PathBuf::from(format!("/dev/shm/xmem2.{uid}.{name}"));
        assert!(
            !shm_path.exists(),
            "Linux 创建者关闭后 {:?} 应消失",
            shm_path
        );
        assert!(Segment::open(&name, false).is_err(), "名字消失后不能再打开");

        // 已打开的双方仍可互相等待和通知
        let a_wait = Arc::clone(&a);
        let t = thread::spawn(move || {
            let t0 = Instant::now();
            let ok = a_wait
                .wait(0, &0u32.to_ne_bytes(), Some(Duration::from_secs(5)))
                .unwrap();
            (ok, t0.elapsed())
        });
        thread::sleep(Duration::from_millis(50));
        b.write(0, &77u32.to_ne_bytes()).unwrap();
        let (ok, dt) = t.join().unwrap();
        assert!(
            ok && dt < Duration::from_millis(450),
            "创建者关闭后，已打开双方仍应能即时通知，实际 {dt:?}"
        );
    }
}
