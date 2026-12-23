//! T6（标准库第二批 SD1–SD15）与 T7（现成假提供方与草稿 FK1–FK17）测试。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_t6t7_{tag}_{}_{n}",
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

#[test]
fn t6_std_second_batch_sd1_to_sd15() {
    let dir = temp_dir("t6");
    fs::write(dir.join("x.pack"), "pack t6app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.date
use std.random

/// 真实宿主测试线（测 SD7 本机时区、SD11 系统种子）。
strand RealHost @1 {
    /// 取系统随机种子。
    tool seed() -> I64 {
        return random.system_seed()
    }

    /// 取本机时区名/偏移。
    tool local_year() -> I64 {
        const dt = date.now(zone: date.Zone.local)
        return dt.year
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("t6_test.x"),
        r#"use std.text
use std.math
use std.date
use std.random
use std.encode
use std.hash
use std.csv

test "SD1-SD3: text.fixed, math.round_to, thousands, pad" {
    expect text.fixed(x: 1.005, digits: 2) == "1.01"
    expect text.fixed(x: 2.675, digits: 2) == "2.68"
    expect text.fixed(x: -0.004, digits: 2) == "0.00"
    expect text.fixed(x: 0.1 + 0.2, digits: 2) == "0.30"
    expect math.round_to(x: 1.005, digits: 2) == 1.01
    expect math.floor_to(x: -1.21, digits: 1) == -1.3
    expect math.ceil_to(x: -1.29, digits: 1) == -1.2
    expect math.trunc_to(x: -1.29, digits: 1) == -1.2
    expect text.thousands("1234567.89") == "1,234,567.89"
    expect text.thousands("-1234") == "-1,234"
    expect text.pad_left(s: "你好", width: 4, fill: '0') == "00你好"
    expect text.pad_right(s: "你好", width: 4, fill: '.') == "你好.."
}

test "SD4-SD6 & SD8: date conversions, add_months, parse/iso, test host UTC 2000" {
    const dt0 = date.now(zone: date.Zone.local)
    expect dt0.year == 2000 and dt0.month == 1 and dt0.day == 1

    const jan31 = date.DateTime {
        year: 2024, month: 1, day: 31,
        hour: 0, minute: 0, second: 0, ns: 0,
    }
    const feb = jan31.add_months(1)
    expect feb.year == 2024 and feb.month == 2 and feb.day == 29

    const iso = "2024-02-29T12:34:56.789Z"
    const inst = date.parse_instant(s: iso, zone: date.Zone.utc)?
    expect date.iso(t: inst, zone: date.Zone.utc) == iso
}

test "SD10-SD11: random determinism in x test" {
    expect random.system_seed() == 1
    var r1 = random.seeded(42)
    var r2 = random.seeded(42)
    for i in 0..20 {
        const a = r1.int(lo: -10, hi: 10)
        const b = r2.int(lo: -10, hi: 10)
        expect a == b
        expect a >= -10 and a <= 10
        const f1 = r1.float()
        const f2 = r2.float()
        expect f1 == f2 and f1 >= 0.0 and f1 < 1.0
    }
    const orig = [1, 2, 3, 4, 5]
    const shuf = r1.shuffle(orig)
    expect shuf.len() == 5 and orig == [1, 2, 3, 4, 5]
}

test "SD12-SD15: encode, hash, csv" {
    const raw = "你好,World!".bytes()
    const b64 = encode.base64(raw)
    expect encode.from_base64(b64) == some(raw)
    expect encode.from_base64("not!valid===") == none
    const hx = encode.hex(raw)
    expect encode.from_hex(hx) == some(raw)
    expect encode.from_hex("0x12") == none
    expect encode.from_hex("abc") == none
    const url = encode.percent("a b+中")
    expect encode.from_percent(url) == some("a b+中")
    expect encode.from_percent("%ZZ") == none

    // FIPS 180-4 SHA-256("abc")
    expect encode.hex(hash.sha256("abc".bytes())) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    // RFC 4231 Test Case 2: HMAC-SHA256("Jefe", "what do ya want for nothing?")
    expect encode.hex(hash.hmac_sha256(key: "Jefe".bytes(), message: "what do ya want for nothing?".bytes())) == "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"

    // CSV roundtrip with quotes, commas, newlines, BOM
    const src = "\u{feff}name,note\r\n\"张三\",\"a, \"\"b\"\"\nc\"\r\n"
    const tbl = csv.parse_table(src)?
    expect tbl.len() == 1
    expect tbl[0].get("name") == some("张三")
    expect tbl[0].get("note") == some("a, \"b\"\nc")
    const wrote = csv.write_table(columns: ["name", "note"], rows: tbl)
    const tbl2 = csv.parse_table(wrote)?
    expect tbl2 == tbl
}
"#,
    )
    .unwrap();

    let r = Command::new(bin_path("x"))
        .args(["test", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "T6 x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // SD9: --xir 0.1 编译 date.Zone.local 应报错说明需要 0.2
    let out01 = dir.join("out01");
    let r01 = Command::new(bin_path("x"))
        .args(["build", "--xir", "0.1", dir.to_str().unwrap(), "--out", out01.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r01.status.code(), Some(0), "SD9: --xir 0.1 用 date.Zone.local 应失败");

    // SD11: 真实宿主系统种子两次调用大概率不同（3 次里至少 2 个不同值）
    let out = dir.join("out");
    let rb = Command::new(bin_path("x"))
        .args(["build", dir.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(rb.status.code(), Some(0));
    let xs = out.join("t6app.RealHost.xs");
    let mut seeds = Vec::new();
    for _ in 0..3 {
        let rh = Command::new(bin_path("xhost"))
            .args([xs.to_str().unwrap(), "--call-json", "1.seed={}"])
            .output()
            .unwrap();
        assert_eq!(rh.status.code(), Some(0));
        seeds.push(String::from_utf8_lossy(&rh.stdout).trim().to_string());
    }
    assert!(
        seeds[0] != seeds[1] || seeds[1] != seeds[2],
        "SD11 真实宿主系统种子不应每次相同: {seeds:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t7_fakes_and_drafts_fk1_to_fk17() {
    let dir = temp_dir("t7");
    fs::write(dir.join("x.pack"), "pack t7app @1.0.0\nallow net \"*\"\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.fs
use std.net
use std.process

fn check_non_neg(v: I64) -> Result[I64, String] {
    if v < 0 {
        return err("余额不足")
    }
    return ok(v)
}

/// 使用两份文件夹、程序、HTTP 及 Preview 草稿的线。
strand App @1 {
    need left: fs.Folder@1
    need right: fs.Folder@1
    need prog: process.Program@1
    need http: net.Http@1

    keep balance: I64 @1 = 100

    /// 从 left 读、写到 right。
    tool copy_file(name: String) -> Result[String, fs.FsErr] uses fire {
        const s = left.read_text(name)?
        fire right.write(path: name, data: s.bytes())?
            compensate none
        return ok(s)
    }

    /// 调程序。
    tool run_cmd(arg: String) -> Result[I32, process.ProcessErr] uses fire {
        const out = fire prog.run(process.Call.of([arg]))?
            compensate none
        return ok(out.code)
    }

    /// 调 HTTP。
    tool fetch(url: String) -> Result[U16, net.NetErr] {
        const resp = http.read(net.Request.get(url))?
        return ok(resp.status)
    }

    /// FK14-FK17: 返回 Preview[I64] 的草稿工具。
    tool withdraw(amount: I64 in 1..=1000) -> Preview[I64] {
        draft {
            return balance - amount
        }
        apply(next) {
            const ok_next = check_non_neg(next)?
            set balance = ok_next
        }
    }

    /// 读取余额。
    tool get_balance() -> I64 {
        return balance
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("t7_test.x"),
        r#"use std.testing
use std.fs
use std.net
use std.process

test "FK1-FK8 & FK13: FakeFolder as two keys, FakeProgram, FakeHttp" {
    const fl = weave testing.FakeFolder as left
    const fr = weave testing.FakeFolder as right
    const fp = weave testing.FakeProgram as prog
    const fh = weave testing.FakeHttp
    const app = weave App

    fl.put(path: "a.txt", body: "\u{feff}hello")
    const copied = fire app.copy_file("a.txt")?
        compensate none
    expect copied == "hello"
    expect fr.content("a.txt") == some("hello")

    // FK4: read_only
    fr.read_only()
    const denied = fire app.copy_file("a.txt")
        compensate none
    expect denied == err(fs.FsErr.denied("a.txt"))

    // FK5: FakeProgram
    fp.answer("ok")
    const code = fire app.run_cmd("hi")?
        compensate none
    expect code == 0
    expect fp.calls().len() == 1

    // FK6: FakeHttp
    fh.answer(part: "example.com", res: net.Response { status: 201, headers: [], body: "created".bytes() })
    expect app.fetch("https://example.com/x") == ok(201)
    expect fh.requests().len() == 1
}

test "FK14-FK17: Preview Draft approve, failed, gone, multiple drafts" {
    const fl = weave testing.FakeFolder as left
    const fr = weave testing.FakeFolder as right
    const fp = weave testing.FakeProgram as prog
    const fh = weave testing.FakeHttp
    const app = weave App
    expect fl.paths().len() == 0 and fr.paths().len() == 0 and fp.calls().len() == 0 and fh.requests().len() == 0

    const d1 = app.withdraw(amount: 30)
    const d2 = app.withdraw(amount: 200)
    expect d1.value == 70
    expect d2.value == -100
    // apply 尚未执行
    expect app.get_balance() == 100

    // d2 余额不足 -> failed
    match d2.approve() {
        ok(_) => {
            expect false
        }
        err(failed(m)) => {
            expect m.contains("余额不足")
        }
        err(gone) => {
            expect false
        }
    }
    expect app.get_balance() == 100

    // d1 提交成功；再次提交 -> gone
    expect d1.approve() == ok(())
    expect app.get_balance() == 70
    expect d1.approve() == err(testing.ApproveErr.gone)
}
"#,
    )
    .unwrap();

    let r = Command::new(bin_path("x"))
        .args(["test", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "T7 x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
