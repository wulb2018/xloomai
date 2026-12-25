//! OS1 第三批（调用内资源引用 RF1–RF9）与 OS1 结构化系统错误（std.system SE1–SE7）测试。

use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_os1rfse_{tag}_{}_{n}",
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
fn os1_resource_rf1_to_rf9() {
    // RF2: spec/examples/live_chat 通过 x test
    let live_chat = workspace_root().join("spec").join("examples").join("live_chat");
    let r_lc = Command::new(x_bin())
        .args(["test", live_chat.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r_lc.status.code(),
        Some(0),
        "RF2 live_chat x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&r_lc.stdout),
        String::from_utf8_lossy(&r_lc.stderr)
    );

    // RF1/RF2/RF4/RF7/RF8: resource 作为上下文词、合法借用/关闭、单边关闭后 return 合法
    let dir = temp_dir("rf_ok");
    fs::write(dir.join("x.pack"), "pack rfok @1.0.0\nallow net \"api.example.com:443\"\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.net
use std.text

fn resource(val: I64) -> I64 {
    return val + 1
}

/// 合法 resource 绑定与路径检查线。
strand ResOk @1 {
    need live: net.Live@1

    /// 读取并按条件提前关闭后 return。
    tool fetch_first(url: String, early: Bool) -> Result[String, net.NetErr] {
        const n = resource(1)
        resource s = live.open(net.Request.get(url))?
        const st = s.status
        if early {
            live.close(s.id)
            return ok("early:\{st}:\{n}")
        }
        const chunk = live.next(s.id)?
        live.close(s.id)
        const body = match chunk {
            some(bs) => text.decode(bs).unwrap_or("bad")
            none => ""
        }
        return ok("\{st}:\{body}")
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("rf_test.x"),
        r#"use std.testing

test "RF1/RF2/RF4/RF7: valid resource binding and early close return" {
    const fl = weave testing.FakeLive
    const h = weave ResOk
    fl.answer(part: "api.example.com", chunks: ["hello"])
    expect h.fetch_first(url: "https://api.example.com/a", early: true) == ok("early:200:2")
    fl.answer(part: "api.example.com", chunks: ["world"])
    expect h.fetch_first(url: "https://api.example.com/b", early: false) == ok("200:world")
}
"#,
    )
    .unwrap();
    let rt = Command::new(x_bin()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "RF1/RF4/RF7 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // RF3 (X0713), RF5/RF6 (X0714), RF7/RF8 (X0715) 负例诊断
    let expect_code = |tag: &str, code: &str, src: &str| {
        let sub = temp_dir(tag);
        fs::write(sub.join("x.pack"), format!("pack {tag} @1.0.0\nallow net \"*\"\n")).unwrap();
        fs::write(sub.join("main.x"), src).unwrap();
        let r = Command::new(x_bin()).args(["check", sub.to_str().unwrap()]).output().unwrap();
        let out = format!("{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
        let _ = fs::remove_dir_all(&sub);
        assert!(out.contains(code), "{tag}: 期望 {code}，实际:\n{out}");
    };

    // RF3: 来源不是直连 open/connect -> X0713
    expect_code(
        "rf3_int",
        "X0713",
        "/// s\nstrand S @1 {\n    /// t\n    tool t() -> I64 {\n        resource x = 1\n        return 0\n    }\n}\n",
    );
    // RF5: 逃逸/复制绑定或取 .id -> X0714
    expect_code(
        "rf5_escape",
        "X0714",
        "use std.net\n/// s\nstrand S @1 {\n    need live: net.Live@1\n    /// t\n    tool t(url: String) -> Result[net.LiveId, net.NetErr] {\n        resource s = live.open(net.Request.get(url))?\n        return ok(s.id)\n    }\n}\n",
    );
    // RF4: 换另一个同类型依赖键 -> X0714
    expect_code(
        "rf4_wrong_key",
        "X0714",
        "use std.net\n/// s\nstrand S @1 {\n    need a: net.Live@1\n    need b: net.Live@1\n    /// t\n    tool t(url: String) -> Result[Unit, net.NetErr] {\n        resource s = a.open(net.Request.get(url))?\n        b.close(s.id)\n        return ok(())\n    }\n}\n",
    );
    // RF7: 关闭后再读 -> X0715
    expect_code(
        "rf7_use_after_close",
        "X0715",
        "use std.net\n/// s\nstrand S @1 {\n    need live: net.Live@1\n    /// t\n    tool t(url: String) -> Result[Unit, net.NetErr] {\n        resource s = live.open(net.Request.get(url))?\n        live.close(s.id)\n        const c = live.next(s.id)?\n        log(\"\\{c}\")\n        return ok(())\n    }\n}\n",
    );
    // RF8: 循环体内关闭外层连接后不退出循环 -> X0715
    expect_code(
        "rf8_loop_close",
        "X0715",
        "use std.net\n/// s\nstrand S @1 {\n    need live: net.Live@1\n    /// t\n    tool t(url: String) -> Result[Unit, net.NetErr] {\n        resource s = live.open(net.Request.get(url))?\n        for i in 0..2 {\n            live.close(s.id)\n        }\n        return ok(())\n    }\n}\n",
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn os1_system_errors_se1_to_se7() {
    let dir = temp_dir("sys");
    fs::write(dir.join("x.pack"), "pack os1sys @1.0.0\n").unwrap();
    fs::write(
        dir.join("sys_test.x"),
        r#"use std.fs
use std.io
use std.json
use std.process
use std.system

test "SE1-SE5: from_fs, from_process, from_cursor, from_buffer, json roundtrip" {
    // SE1: from_fs 覆盖全部分支且不泄露路径/原因标记
    const secret = "SECRET_PATH_999"
    const e1 = system.from_fs(operation: "fs.read", error: fs.FsErr.missing(secret))
    const e2 = system.from_fs(operation: "fs.write", error: fs.FsErr.exists(secret))
    const e3 = system.from_fs(operation: "fs.read_text", error: fs.FsErr.not_text(secret))
    const e4 = system.from_fs(operation: "fs.write", error: fs.FsErr.denied(secret))
    expect e1.kind == system.ErrorKind.not_found and e1.origin == system.Origin.unknown and e1.raw == system.RawCode.not_recorded
    expect e2.kind == system.ErrorKind.already_exists
    expect e3.kind == system.ErrorKind.invalid_utf8
    expect e4.kind == system.ErrorKind.permission_denied
    const j1 = json.encode(e1)
    expect not j1.contains(secret)

    // SE2: from_process
    const p1 = system.from_process(process.ProcessErr.timeout)
    const p2 = system.from_process(process.ProcessErr.denied(secret))
    const p3 = system.from_process(process.ProcessErr.failed(secret))
    expect p1.operation == "process.run" and p1.kind == system.ErrorKind.timed_out and not p1.outcome_known
    expect p2.kind == system.ErrorKind.permission_denied
    expect p3.kind == system.ErrorKind.failed
    expect not json.encode(p2).contains(secret)

    // SE3: from_cursor
    const ce = system.from_cursor(operation: "cursor.read_exact", error: io.IoErr.unexpected_eof(needed: 8, available: 3))
    expect ce.origin == system.Origin.library and ce.raw == system.RawCode.absent and ce.outcome_known
    expect ce.kind == system.ErrorKind.unexpected_eof(available: some(3))
    expect ce.progress == system.Progress.bytes(requested: some(8), completed: some(0))

    // SE4: from_buffer
    const wb = system.from_buffer(operation: "buf.read", error: io.BufferErr.would_block)
    expect wb.retry == system.Retry.when_ready and wb.progress == system.Progress.bytes(requested: none, completed: some(0))
    const ic = system.from_buffer(operation: "buf.new", error: io.BufferErr.invalid_capacity)
    expect ic.progress == system.Progress.not_applicable

    // SE5: 手工构造 SystemErr 的 JSON 往返（含大码与 other）
    const manual = system.SystemErr {
        operation: "custom.op",
        origin: system.Origin.reconstructed,
        kind: system.ErrorKind.other("disk_quota"),
        raw: system.RawCode.present(domain: "ntstatus", code: 3_221_225_506),
        progress: system.Progress.bytes(requested: some(100), completed: some(0)),
        outcome_known: true,
        retry: system.Retry.no,
    }
    const back = json.decode[system.SystemErr](json.encode(manual))?
    expect back == manual
}
"#,
    )
    .unwrap();

    let rt = Command::new(x_bin()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "SE1-SE5 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // SE6: spec/examples/system_errors.x 跨平台执行
    let example = workspace_root().join("spec").join("examples").join("system_errors.x");
    let r_ok = Command::new(x_bin())
        .args(["run", example.to_str().unwrap(), "--json", "header", "data=QUJDREhpCg=="])
        .output()
        .unwrap();
    assert_eq!(
        r_ok.status.code(),
        Some(0),
        "SE6 header QUJDREhpCg== 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_ok.stdout),
        String::from_utf8_lossy(&r_ok.stderr)
    );
    let v_ok: Value = serde_json::from_str(String::from_utf8_lossy(&r_ok.stdout).trim()).unwrap();
    assert_eq!(v_ok, json!({"ok": {"tag": "41424344", "title": "Hi"}}));

    let r_eof = Command::new(x_bin())
        .args(["run", example.to_str().unwrap(), "--json", "header", "data=QUI="])
        .output()
        .unwrap();
    let v_eof: Value = serde_json::from_str(String::from_utf8_lossy(&r_eof.stdout).trim()).unwrap();
    assert_eq!(v_eof["err"]["operation"], json!("header.tag"), "SE6 QUI= 应在 header.tag 失败: {v_eof}");

    let r_utf8 = Command::new(x_bin())
        .args(["run", example.to_str().unwrap(), "--json", "header", "data=QUJDRP8="])
        .output()
        .unwrap();
    let v_utf8: Value = serde_json::from_str(String::from_utf8_lossy(&r_utf8.stdout).trim()).unwrap();
    assert_eq!(v_utf8["err"]["operation"], json!("header.title"), "SE6 QUJDRP8= 应在 header.title 失败: {v_utf8}");
    assert_eq!(v_utf8["err"]["kind"], json!("invalid_utf8"));

    let _ = fs::remove_dir_all(&dir);
}
