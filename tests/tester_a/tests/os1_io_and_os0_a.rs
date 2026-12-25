//! OS1 第一批（std.io 内存游标 IO1–IO7）与 OS0（tools/os0/probe.py OS0L1/OS0L4）测试。

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_os1io_{tag}_{}_{n}",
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
fn os1_io_cursor_io1_to_io7() {
    let dir = temp_dir("io");
    fs::write(dir.join("x.pack"), "pack os1io @1.0.0\n").unwrap();
    fs::write(
        dir.join("io_test.x"),
        r#"use std.io
use std.encode

test "IO1-IO6: cursor copy, read, read_exact, seek, negative and I64 bounds" {
    const raw = Bytes.of([0, 255, 129, 65, 66])
    var c1 = io.cursor(raw)
    var c2 = c1
    expect c1.position == 0 and c2.position == 0

    // IO1 & IO2: 独立移动、保留 00/ff、零长度、超剩余、到末尾再读
    expect c1.read(0) == ok(Bytes.of([]))
    expect c1.position == 0
    expect c1.read(2) == ok(Bytes.of([0, 255]))
    expect c1.position == 2 and c2.position == 0
    expect c1.read(10) == ok(Bytes.of([129, 65, 66]))
    expect c1.position == 5
    expect c1.read(1) == ok(Bytes.of([]))

    // IO2: UTF-8 字符从中间切开
    var cu = io.cursor("你好".bytes())
    const h1 = cu.read(2)?
    const h2 = cu.read(4)?
    expect h1.len() == 2 and h2.len() == 4
    expect Bytes.join([h1, h2]) == "你好".bytes()

    // IO3: read_exact 成功、不足时保留位置、末尾读 0 和非 0
    expect c2.read_exact(3) == ok(Bytes.of([0, 255, 129]))
    expect c2.position == 3
    expect c2.read_exact(4) == err(io.IoErr.unexpected_eof(needed: 4, available: 2))
    expect c2.position == 3
    expect c2.read(2) == ok(Bytes.of([65, 66]))
    expect c2.read_exact(0) == ok(Bytes.of([]))
    expect c2.read_exact(1) == err(io.IoErr.unexpected_eof(needed: 1, available: 0))

    // IO4: SeekFrom start/current/end、超过末尾不补零、再回来
    expect c2.seek(io.SeekFrom.start(1)) == ok(1)
    expect c2.seek(io.SeekFrom.current(-1)) == ok(0)
    expect c2.seek(io.SeekFrom.end(-2)) == ok(3)
    expect c2.read_exact(2) == ok(Bytes.of([65, 66]))
    expect c2.seek(io.SeekFrom.start(100)) == ok(100)
    expect c2.read(5) == ok(Bytes.of([]))
    expect c2.position == 100
    expect c2.seek(io.SeekFrom.end(-1)) == ok(4)
    expect encode.hex(c2.read_exact(1)?) == "42"

    // IO5: 负长度、负位置、手工负位置及恢复
    expect c2.read(-1) == err(io.IoErr.invalid_length)
    expect c2.read_exact(-5) == err(io.IoErr.invalid_length)
    expect c2.seek(io.SeekFrom.start(-1)) == err(io.IoErr.invalid_position)
    expect c2.seek(io.SeekFrom.end(-10)) == err(io.IoErr.invalid_position)
    expect c2.position == 5

    var bad = io.Cursor { data: raw, position: -3 }
    expect bad.read(1) == err(io.IoErr.invalid_position)
    expect bad.seek(io.SeekFrom.current(5)) == err(io.IoErr.invalid_position)
    expect bad.seek(io.SeekFrom.start(0)) == ok(0)
    expect bad.read(1) == ok(Bytes.of([0]))

    // IO6: I64 上下界不溢出、极大读长度按剩余截取
    const max_i64: I64 = 9_223_372_036_854_775_807
    const min_i64: I64 = -9_223_372_036_854_775_807 - 1
    expect c2.seek(io.SeekFrom.start(max_i64)) == ok(max_i64)
    expect c2.seek(io.SeekFrom.current(1)) == err(io.IoErr.invalid_position)
    expect c2.seek(io.SeekFrom.current(min_i64)) == err(io.IoErr.invalid_position)
    expect c2.seek(io.SeekFrom.start(1)) == ok(1)
    expect c2.read(max_i64) == ok(Bytes.of([255, 129, 65, 66]))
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
        "IO1-IO6 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // IO1 负例：对 const Cursor 调用可变方法报 X0711
    let bad_dir = temp_dir("io_x0711");
    let bad_f = bad_dir.join("const_mut.x");
    fs::write(
        &bad_f,
        "use std.io\nfn f() -> Result[Bytes, io.IoErr] {\n    const c = io.cursor(\"abc\".bytes())\n    return c.read(1)\n}\n",
    )
    .unwrap();
    let r_bad = Command::new(x_bin())
        .args(["check", bad_f.to_str().unwrap()])
        .output()
        .unwrap();
    let out_bad = format!(
        "{}{}",
        String::from_utf8_lossy(&r_bad.stdout),
        String::from_utf8_lossy(&r_bad.stderr)
    );
    assert!(out_bad.contains("X0711"), "IO1 对常量调用可变方法应报 X0711:\n{out_bad}");

    // IO7: x run spec/examples/byte_reader.x extract hex=00ff8100 offset=-3 count=2 exact=true -> ff81
    let example = workspace_root().join("spec").join("examples").join("byte_reader.x");
    let r_ex = Command::new(x_bin())
        .args([
            "run",
            example.to_str().unwrap(),
            "extract",
            "hex=00ff8100",
            "offset=-3",
            "count=2",
            "exact=true",
        ])
        .output()
        .unwrap();
    assert_eq!(
        r_ex.status.code(),
        Some(0),
        "IO7 byte_reader 示例运行失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_ex.stdout),
        String::from_utf8_lossy(&r_ex.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&r_ex.stdout).trim(),
        "ff81",
        "IO7 byte_reader 输出不符"
    );

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad_dir);
}

#[test]
fn os0_probe_json_stability_and_redaction() {
    let probe = workspace_root().join("tools").join("os0").join("probe.py");
    if !probe.exists() {
        return;
    }
    let py = ["python3", "python"].into_iter().find(|cmd| {
        Command::new(cmd)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    let Some(py) = py else {
        return;
    };

    let run_once = || {
        let out = Command::new(py)
            .arg(&probe)
            .env("X_FAKE_SECRET_TOKEN", "os0-super-secret-value-98765")
            .env("DISPLAY", "invalid-display-sentinel-xyz")
            .output()
            .expect("run probe.py");
        assert_eq!(
            out.status.code(),
            Some(0),
            "OS0 probe.py 失败:\nstderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8(out.stdout).expect("UTF-8 stdout");
        let v: Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("OS0 stdout 非合法 JSON ({e}):\n{text}"));
        assert!(
            !text.contains("os0-super-secret-value-98765")
                && !text.contains("invalid-display-sentinel-xyz"),
            "OS0L4 JSON 不应泄露环境变量原文:\n{text}"
        );
        v
    };

    let v1 = run_once();
    let v2 = run_once();
    assert_eq!(v1, v2, "OS0L1 同一环境两次运行 JSON 应稳定一致");
}
