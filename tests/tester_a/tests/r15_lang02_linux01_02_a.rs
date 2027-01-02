//! 第 15 轮 lang-02（if 选值与 if/while const）、linux-01（英文探针）、linux-02（Linux 安装包兼容性）验收测试。
//!
//! 依据：`tests/scope/r15-lang-02.md`、`r15-linux-01.md`、`r15-linux-02.md`。
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_r15l2_{tag}_{}_{n}",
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

fn assert_x_test_all_pass(pkg: &Path, expected: usize) {
    let r = Command::new(bin_path("x"))
        .args(["test", "--json", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&r.stdout);
    let stderr = String::from_utf8_lossy(&r.stderr);
    assert_eq!(
        r.status.code(),
        Some(0),
        "x test {:?} 失败:\nstdout={stdout}\nstderr={stderr}",
        pkg
    );
    let mut passed = 0usize;
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if v.get("test").is_some() {
                assert_eq!(v["status"], "pass", "测试失败: {v}");
                passed += 1;
            }
        }
    }
    assert_eq!(passed, expected, "预期通过 {expected} 项，实际 {passed}:\n{stdout}");
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

// ============================================================================
// lang-02: if 表达式、if const / while const（A1–A9）
// ============================================================================

#[test]
fn r15_lang02_if_value_and_option_bind_runtime() {
    let dir = temp_dir("lang02_rt");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack lang02pkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 用户记录。
pub record User {
    name: String
    age: I64
    tags: List[String]
}

fn classify(n: I64) -> String {
    const one = if n > 100 { "big" } else if n > 10 { "middle" } else { "small" }
    const multi = if n > 100 {
        "big"
    } else {
        "small"
    }
    return "\{one}:\{multi}"
}

fn must_pos(n: I64) -> I64 {
    return if n >= 0 { n } else { fail("negative") }
}

fn pick_list_arg(xs: List[I64]) -> I64 {
    var local = xs
    local.push(999)
    return local[0]
}

fn return_if_list(flag: Bool, xs: List[I64], ys: List[I64]) -> List[I64] {
    return if flag { xs } else { ys }
}

fn expected_typed_branches(mode: I64) -> String {
    const xs: List[I64] = if mode == 0 { [] } else { [1, 2] }
    const opt: Option[I64] = if mode == 0 { none } else { some(9) }
    const res: Result[I64, String] = if mode == 0 { err("no") } else { ok(7) }
    const in_match = match mode {
        0 => if true { "m0" } else { "m1" }
        _ => if false { "m2" } else { "m3" }
    }
    const mapped = [1, 2, 3].map(|x| if x % 2 == 0 { x * 10 } else { x })
    const in_interp = "val=\{if mode == 0 { 10 } else { 20 }}"
    return "\{xs.len()}:\{opt.unwrap_or(-1)}:\{res.unwrap_or(-1)}:\{in_match}:\{mapped[1]}:\{in_interp}"
}

/// lang-02 等待与循环测试线。
strand Demo @1 {
    var items: List[I64] = [10, 20, 30]

    fn get_opt(flag: Bool) -> Option[List[I64]] {
        if flag {
            return some(items)
        }
        return none
    }

    /// A4: if const 与 while const 中间有 wait，等待后读取绑定值仍正确。
    tool delayed_bind() -> String {
        var got_if = -1
        if const xs = get_opt(true) {
            wait 10ms
            items.push(999)
            set got_if = xs.len()
        } else {
            set got_if = -2
        }

        var q: List[I64] = [1, 2, 3, 4]
        var sum: I64 = 0
        while const v = q.pop() {
            wait 1ms
            set sum = sum + v
        }
        return "\{got_if}:\{sum}:\{items.len()}"
    }

    /// A5: while const 连续弹出大量项并求和，用于检查内存不涨。
    tool drain_sum(n: I64) -> I64 {
        var q: List[I64] = []
        for i in 0..n {
            q.push(i)
        }
        var sum: I64 = 0
        while const v = q.pop() {
            set sum = sum + v
        }
        return sum
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("lang02_test.x"),
        r#"test "lang-02 A1 单行/多行/if const/else if const/while const/嵌套/Never/期望类型" {
    expect classify(101) == "big:big"
    expect classify(50) == "middle:small"
    expect classify(1) == "small:small"
    expect must_pos(7) == 7

    var users: Map[String, User] = Map.new()
    users.insert(key: "alice", value: User { name: "alice", age: 23, tags: ["a"] })
    var guests: Map[String, User] = Map.new()
    guests.insert(key: "bob", value: User { name: "bob", age: 42, tags: ["g"] })

    var log_out: List[String] = []
    for who in ["alice", "bob", "nobody"] {
        if const u = users.get(who) {
            log_out.push("u:\{u.age}")
        } else if const g = guests.get(who) {
            log_out.push("g:\{g.age}")
        } else {
            log_out.push("none")
        }
        const age = if const u = users.get(who) { u.age } else { 0 }
        log_out.push("age:\{age}")
    }
    expect log_out == ["u:23", "age:23", "g:42", "age:0", "none", "age:0"]

    // 期望类型驱动 [] / none / err / match 分支 / lambda / 插值
    expect expected_typed_branches(0) == "0:-1:-1:m0:20:val=10"
    expect expected_typed_branches(1) == "2:9:7:m3:20:val=20"
}

test "lang-02 A2 A3 分支选值与传参/返回值的值独立性" {
    var s1 = "orig-s"
    var s2 = "other-s"
    var l1: List[I64] = [1, 2]
    var l2: List[I64] = [8, 9]
    var u1 = User { name: "u1", age: 10, tags: ["t1"] }
    var u2 = User { name: "u2", age: 20, tags: ["t2"] }
    var o1: Option[List[I64]] = some([5, 6])
    var o2: Option[List[I64]] = some([7, 8])

    const picked_s = if true { s1 } else { s2 }
    var picked_l = if true { l1 } else { l2 }
    var picked_u = if true { u1 } else { u2 }
    const picked_o = if true { o1 } else { o2 }

    set s1 = "changed-s"
    l1.push(99)
    picked_l.push(88)
    u1.tags.push("mut-orig")
    picked_u.tags.push("mut-pick")
    set o1 = none

    expect picked_s == "orig-s"
    expect l1 == [1, 2, 99] and picked_l == [1, 2, 88]
    expect u1.tags == ["t1", "mut-orig"] and picked_u.tags == ["t1", "mut-pick"]
    expect picked_o == some([5, 6])

    // A3: f(if a { xs } else { ys }) 与 return if a { xs } else { ys }
    var xs: List[I64] = [3, 4]
    var ys: List[I64] = [5, 6]
    expect pick_list_arg(if true { xs } else { ys }) == 3
    expect xs == [3, 4]
    var ret = return_if_list(flag: true, xs: xs, ys: ys)
    ret.push(77)
    expect xs == [3, 4]
    xs.push(66)
    expect ret == [3, 4, 77]
}

test "lang-02 A4 工具内 if const 与 while const 跨 wait" {
    const d = weave Demo
    expect d.delayed_bind() == "3:10:4"
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 3);

    // A5: while const 大循环经 Runtime 运行，核对结果和 live_region_bytes 不随次数增长
    let out_dir = dir.join("out");
    build_x(&pkg, &out_dir);
    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out_dir.join("lang02pkg.Demo.xs")).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    let tools = Tools::bind(&rt, id).unwrap();
    let mut warmup_bytes = 0usize;
    for round in 0..10 {
        let resp = tools
            .call("drain_sum", r#"{"n":20000}"#, Some(Duration::from_secs(10)))
            .unwrap();
        let val = match resp {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("unexpected draft"),
        };
        assert_eq!(val, Value::from(199990000i64));
        if round == 2 {
            warmup_bytes = rt.live_region_bytes();
        }
    }
    let final_bytes = rt.live_region_bytes();
    assert!(
        final_bytes <= warmup_bytes + 64 * 1024,
        "lang-02 A5 while const 循环后内存不应涨: warmup={warmup_bytes}, final={final_bytes}"
    );
    drop(tools);
    rt.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn r15_lang02_diagnostics_fmt_and_repo_checks() {
    let dir = temp_dir("lang02_diag");

    // A6: 少写 else (X0035)、分支写语句 (X0020)、if const Bool (X0320)、if const Result (X0320)、if const 写类型 (X0020)
    let diag_cases = [
        (
            "no_else.x",
            "fn f(ok_flag: Bool) -> I64 {\n    const x = if ok_flag { 1 }\n    return x\n}\n",
            "X0035",
            "else",
        ),
        (
            "stmt_branch.x",
            "fn f(ok_flag: Bool) -> I64 {\n    const x = if ok_flag { return 1 } else { 2 }\n    return x\n}\n",
            "X0020",
            "expression",
        ),
        (
            "bind_bool.x",
            "fn f(ok_flag: Bool) -> I64 {\n    if const x = ok_flag {\n        return 1\n    }\n    return 0\n}\n",
            "X0320",
            "leave out",
        ),
        (
            "bind_res.x",
            "fn f(r: Result[I64, String]) -> I64 {\n    if const x = r {\n        return x\n    }\n    return 0\n}\n",
            "X0320",
            ".ok()",
        ),
        (
            "bind_typed.x",
            "fn f(o: Option[I64]) -> I64 {\n    if const x: I64 = o {\n        return x\n    }\n    return 0\n}\n",
            "X0020",
            "",
        ),
        // A7: else 用绑定 (X0170)、重名 (X0173)、未用 (X0174)
        (
            "else_uses_bind.x",
            "fn f(o: Option[I64]) -> I64 {\n    if const x = o {\n        return x\n    } else {\n        return x\n    }\n}\n",
            "X0170",
            "",
        ),
        (
            "shadow.x",
            "fn f(o: Option[I64]) -> I64 {\n    const x = 1\n    if const x = o {\n        return x\n    }\n    return x\n}\n",
            "X0173",
            "",
        ),
        (
            "unused.x",
            "fn f(o: Option[I64]) -> I64 {\n    if const x = o {\n        return 1\n    }\n    return 0\n}\n",
            "X0174",
            "",
        ),
    ];
    for (name, src, code, want_text) in diag_cases {
        let p = dir.join(name);
        fs::write(&p, src).unwrap();
        let rep = x_sema::check_paths(&[p.to_str().unwrap()]).unwrap();
        assert!(
            rep.diags.iter().any(|fd| {
                fd.diag.code == code
                    && (want_text.is_empty()
                        || fd.diag.message.contains(want_text)
                        || fd.diag.hint.as_deref().unwrap_or("").contains(want_text))
            }),
            "lang-02 A6/A7 {name} 应报 {code}（含 `{want_text}`）: {:?}",
            rep.diags
        );
    }

    // A8: x fmt 整理一行、换行、嵌套 if 表达式，整理两次完全一致且仍可通过检查
    let fmt_file = dir.join("fmt02.x");
    fs::write(
        &fmt_file,
        r#"fn demo(n: I64, o: Option[I64]) -> String {
    const a = if n > 10 { "big" } else if n > 0 { "mid" } else { "low" }
    const b = if n > 10 {
        "tall"
    } else {
        "short"
    }
    const c = if const v = o { if v > 0 { "pos" } else { "zero" } } else { "none" }
    const m = match n {
        0 => if true { "z" } else { "nz" }
        _ => "o"
    }
    const xs = [1, 2].map(|k| if k > 1 { k * 2 } else { k })
    return "\{a}:\{b}:\{c}:\{m}:\{xs[0]}:\{if n == 0 { 1 } else { 2 }}"
}
"#,
    )
    .unwrap();
    let f1 = Command::new(bin_path("x"))
        .args(["fmt", fmt_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(f1.status.code(), Some(0), "x fmt 失败: {}", String::from_utf8_lossy(&f1.stderr));
    let after1 = fs::read_to_string(&fmt_file).unwrap();
    let f2 = Command::new(bin_path("x"))
        .args(["fmt", "--check", fmt_file.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        f2.status.code(),
        Some(0),
        "lang-02 A8 二次 x fmt --check 应幂等:\nafter1=\n{after1}\nstderr={}",
        String::from_utf8_lossy(&f2.stderr)
    );
    let rep_fmt = x_sema::check_paths(&[fmt_file.to_str().unwrap()]).unwrap();
    assert!(rep_fmt.diags.is_empty(), "格式化后检查应 0 诊断: {:?}", rep_fmt.diags);

    // A9: examples/pick 与 ide/x 通过 x check
    for rel in ["examples/pick", "ide/x"] {
        let target = workspace_root().join(rel);
        let chk = Command::new(bin_path("x"))
            .args(["check", target.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(
            chk.status.code(),
            Some(0),
            "lang-02 A9 x check {rel} 失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&chk.stdout),
            String::from_utf8_lossy(&chk.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// linux-01 & linux-02: 英文探针核对 + Linux 安装包兼容性脚本核对（A1–A7）
// ============================================================================

#[test]
fn r15_linux01_and_linux02_scripts_and_package_checks() {
    let root = workspace_root();
    let dir = temp_dir("linux01_02");

    // --- linux-01 A6: tools/ 下无旧中文报错 ---
    let forbidden = [
        "需要 XIR",
        "嵌套太深",
        "持锁不得",
        "调用已取消",
        "操作选项不合法",
    ];
    let tools_dir = root.join("tools");
    let py_scan = r#"
import pathlib, sys
root = pathlib.Path(sys.argv[1])
needles = sys.argv[2:]
hits = []
for p in root.rglob('*'):
    if p.is_file() and 'target' not in p.parts:
        try:
            txt = p.read_text(encoding='utf-8')
        except Exception:
            continue
        for i, line in enumerate(txt.splitlines(), 1):
            for n in needles:
                if n in line:
                    hits.append(f'{p}:{i}:{n}')
if hits:
    print('\n'.join(hits))
    sys.exit(1)
"#;
    let py_cmd = if cfg!(windows) { "python" } else { "python3" };
    let r_scan = Command::new(py_cmd)
        .arg("-X")
        .arg("utf8")
        .arg("-c")
        .arg(py_scan)
        .arg(&tools_dir)
        .args(forbidden)
        .output()
        .unwrap();
    assert_eq!(
        r_scan.status.code(),
        Some(0),
        "linux-01 A6 tools/ 不应残留旧中文报错:\n{}",
        String::from_utf8_lossy(&r_scan.stdout)
    );

    // linux-01 A7: tools/ci/crates.py NEEDS_HOST 含 example_programs_pass
    let crates_py = fs::read_to_string(root.join("tools").join("ci").join("crates.py")).unwrap();
    assert!(
        crates_py.contains("\"example_programs_pass\""),
        "linux-01 A7 NEEDS_HOST 应包含 example_programs_pass"
    );

    // --- linux-02 A2–A5: linux_package.py check & pack 全部正反例 ---
    // 使用当前仓库 HEAD，确保在浅克隆（如 GitHub Actions fetch-depth: 1）下 git show 可查到提交时间。
    let rev = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(rev.status.success(), "git rev-parse HEAD 失败");
    let commit_owned = String::from_utf8_lossy(&rev.stdout).trim().to_string();
    let commit = commit_owned.as_str();
    let lp_script = root.join("tools").join("release").join("linux_package.py");
    let py_driver = r##"
import hashlib, io, json, pathlib, subprocess, sys, tarfile

root = pathlib.Path(sys.argv[1])
tmp = pathlib.Path(sys.argv[2])
lp = pathlib.Path(sys.argv[3])
commit = sys.argv[4]

def fake_elf(tag: bytes, machine: int = 62) -> bytes:
    # 64-byte ELF64 little-endian header + payload
    hdr = bytearray(64)
    hdr[0:4] = b'\x7fELF'
    hdr[4] = 2  # ELFCLASS64
    hdr[5] = 1  # ELFDATA2LSB
    hdr[6] = 1
    hdr[16:18] = (3).to_bytes(2, 'little')
    hdr[18:20] = machine.to_bytes(2, 'little')
    return bytes(hdr) + tag

def write_tar(path: pathlib.Path, *, commit_str=commit, glibc="2.28", libs=None,
              omit=None, extra=None, symlink=False, dup=False, arch=62):
    if libs is None:
        libs = ["libc.so.6", "libm.so.6"]
    entries = [
        ("commit", (commit_str + "\n").encode()),
        ("rustc", b"rustc 1.95.0 (fake)\n"),
        ("needs.json", json.dumps({"glibc": glibc, "libraries": libs}).encode()),
        ("x", fake_elf(b"x-bin", arch)),
        ("xhost", fake_elf(b"xhost-bin", arch)),
        ("xtest", fake_elf(b"xtest-bin", arch)),
        ("licenses/README.md", b"# lic\n"),
        ("licenses/texts.txt", b"text\n"),
        ("licenses/rust-std.html", b"<html></html>\n"),
    ]
    with tarfile.open(path, "w") as tf:
        for name, data in entries:
            if omit == name:
                continue
            ti = tarfile.TarInfo(name)
            ti.size = len(data)
            tf.addfile(ti, io.BytesIO(data))
            if dup and name == "x":
                ti2 = tarfile.TarInfo(name)
                ti2.size = len(data)
                tf.addfile(ti2, io.BytesIO(data))
        if extra:
            ti = tarfile.TarInfo(extra)
            ti.size = 1
            tf.addfile(ti, io.BytesIO(b"z"))
        if symlink:
            ti = tarfile.TarInfo("link")
            ti.type = tarfile.SYMTYPE
            ti.linkname = "x"
            tf.addfile(ti)

def run_lp(*args):
    return subprocess.run(
        [sys.executable, "-X", "utf8", str(lp), *map(str, args)],
        cwd=root, capture_output=True, text=True
    )

# A2: 合法包通过
good = tmp / "good.tar"
write_tar(good)
r = run_lp("check", good, commit)
assert r.returncode == 0, f"A2 failed: {r.stderr}"

# A3: 坏包全拒绝，glibc 2.4 通过
bad_specs = [
    ("bad_commit", dict(commit_str="0" * 40)),
    ("omit_xtest", dict(omit="xtest")),
    ("extra_file", dict(extra="extra.txt")),
    ("symlink", dict(symlink=True)),
    ("glibc_2_34", dict(glibc="2.34")),
    ("dup", dict(dup=True)),
    ("bad_arch", dict(arch=183)),  # aarch64
]
for label, kw in bad_specs:
    p = tmp / f"{label}.tar"
    write_tar(p, **kw)
    rb = run_lp("check", p, commit)
    assert rb.returncode != 0, f"A3 {label} should fail but returned 0"

p24 = tmp / "glibc_2_4.tar"
write_tar(p24, glibc="2.4")
r24 = run_lp("check", p24, commit)
assert r24.returncode == 0, f"A3 glibc 2.4 should pass: {r24.stderr}"

# A4: 两次 pack 产出 SHA-256 完全一致，权限 755/644，uid/gid=0，写出 linux.rustc
stage = tmp / "x-0.0.0-linux-x64"
stage.mkdir()
(stage / "README.md").write_text("Needs glibc 2.28 or newer\n", encoding="utf-8")
(stage / "notes.txt").write_text("hello\n", encoding="utf-8")
out1 = tmp / "out1.tar.gz"
out2 = tmp / "out2.tar.gz"
rp1 = run_lp("pack", good, commit, stage, out1)
assert rp1.returncode == 0, f"A4 pack1 failed: {rp1.stderr}"
rp2 = run_lp("pack", good, commit, stage, out2)
assert rp2.returncode == 0, f"A4 pack2 failed: {rp2.stderr}"
h1 = hashlib.sha256(out1.read_bytes()).hexdigest()
h2 = hashlib.sha256(out2.read_bytes()).hexdigest()
assert h1 == h2, f"A4 SHA-256 mismatch: {h1} != {h2}"
assert (tmp / "linux.rustc").read_text(encoding="utf-8").strip() == "rustc 1.95.0 (fake)"

with tarfile.open(out1, "r:gz") as tf:
    members = tf.getmembers()
    names = [m.name for m in members]
    assert names == sorted(names), "A4 members must be sorted"
    for m in members:
        assert m.uid == 0 and m.gid == 0 and m.uname == "" and m.gname == ""
        base = pathlib.Path(m.name).name
        if m.isdir() or base in ("x", "xhost", "xtest"):
            assert m.mode == 0o755, f"A4 {m.name} mode={oct(m.mode)}"
        else:
            assert m.mode == 0o644, f"A4 {m.name} mode={oct(m.mode)}"

# A5: README.md 写成 glibc 2.34 -> 拒绝 pack
(stage / "README.md").write_text("Needs glibc 2.34 or newer\n", encoding="utf-8")
rp_bad = run_lp("pack", good, commit, stage, tmp / "bad.tar.gz")
assert rp_bad.returncode != 0, "A5 README with glibc 2.34 should fail pack"

# --- linux-06 A4: linux_package.py same 正反例 ---
rs_ok = run_lp("same", good, commit, out1)
assert rs_ok.returncode == 0, f"linux-06 A4 valid same failed: {rs_ok.stderr}"

def mutate_pkg(dst: pathlib.Path, mode: str):
    with tarfile.open(out1, "r:gz") as src, tarfile.open(dst, "w:gz") as out:
        for m in src.getmembers():
            data = src.extractfile(m).read() if m.isfile() else None
            rel = m.name.split("/", 1)[1] if "/" in m.name else ""
            if mode == "omit_xtest" and rel == "xtest":
                continue
            if mode == "tamper_xhost" and rel == "xhost":
                data = bytearray(data)
                data[-1] ^= 0x01
                data = bytes(data)
                m.size = len(data)
            if mode == "tamper_license" and rel == "licenses/texts.txt":
                data = b"TAMPERED\n"
                m.size = len(data)
            if mode == "noexec_x" and rel == "x":
                m.mode = 0o644
            if mode == "symlink_license" and rel == "licenses/README.md":
                m.type = tarfile.SYMTYPE
                m.linkname = "texts.txt"
                m.size = 0
                data = None
            out.addfile(m, io.BytesIO(data) if data is not None else None)
            if mode == "dup_xhost" and rel == "xhost":
                ti = tarfile.TarInfo(m.name)
                ti.mode = 0o755
                ti.size = len(data)
                out.addfile(ti, io.BytesIO(data))
            if mode == "dot_xhost" and rel == "xhost":
                ti = tarfile.TarInfo("x-0.0.0-linux-x64/./xhost")
                ti.mode = 0o755
                ti.size = len(data)
                out.addfile(ti, io.BytesIO(data))
        if mode == "second_root":
            ti = tarfile.TarInfo("other/extra.txt")
            ti.size = 1
            out.addfile(ti, io.BytesIO(b"x"))

for mode, want_err in [
    ("tamper_xhost", "content mismatch"),
    ("tamper_license", "content mismatch"),
    ("omit_xtest", "missing files"),
    ("noexec_x", "not executable"),
    ("dup_xhost", "duplicate or non-regular"),
    ("dot_xhost", "non-canonical path"),
    ("symlink_license", "duplicate or non-regular"),
    ("second_root", "unexpected directory"),
]:
    mp = tmp / f"same_{mode}.tar.gz"
    mutate_pkg(mp, mode)
    rm = run_lp("same", good, commit, mp)
    assert rm.returncode == 2, f"linux-06 A4 {mode} expected exit 2, got {rm.returncode}: {rm.stderr}"
    assert want_err in rm.stderr, f"linux-06 A4 {mode} missing `{want_err}`: {rm.stderr}"

rs_bad_commit = run_lp("same", good, "0" * 40, out1)
assert rs_bad_commit.returncode == 2, f"linux-06 A4 wrong commit should exit 2: {rs_bad_commit.stderr}"

# --- linux-06 A2: tools/ci/linux.py compare 不漏看崩溃、目标数不符与未识别通过行 ---
import importlib.util, os
os.environ.pop("GITHUB_STEP_SUMMARY", None)
sys.path.insert(0, str(root / "tools" / "ci"))
spec = importlib.util.spec_from_file_location("ci_linux", root / "tools" / "ci" / "linux.py")
ci_linux = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_linux)
notes = []
ci_linux.note = lambda *a: notes.append(a)
# 1) 正常通过 + 已知失败 -> True
ok_log = (
    "     Running tests/sample.rs (target/debug/deps/sample-1)\n"
    "running 2 tests\n"
    "test good_case ... ok\n"
    "test missing ... FAILED\n"
    "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n"
    "error: 1 target failed:\n"
    "    `-p a --test sample`\n"
)
assert ci_linux.compare(101, ok_log, {("sample", "missing"): "known"}) is True, "linux-06 A2 known failure should pass"
# 2) 崩溃（无 test result 汇总） -> False
crash_log = (
    "     Running tests/broken.rs (target/debug/deps/broken-1)\n"
    "running 1 test\n"
)
assert ci_linux.compare(101, crash_log, {}) is False, "linux-06 A2 crash without summary must fail"
# 3) cargo 报告 2 个失败目标但日志仅见 1 个 -> False
mismatch_log = (
    "     Running tests/sample.rs (target/debug/deps/sample-1)\n"
    "running 1 test\n"
    "test missing ... FAILED\n"
    "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n"
    "error: 2 targets failed:\n"
    "    `-p a --test sample`\n"
)
assert ci_linux.compare(101, mismatch_log, {("sample", "missing"): "known"}) is False, "linux-06 A2 failed target count mismatch must fail"
print("LINUX02_AND_06_PY_OK")
"##;
    let r_lp = Command::new(py_cmd)
        .arg("-X")
        .arg("utf8")
        .arg("-c")
        .arg(py_driver)
        .arg(&root)
        .arg(&dir)
        .arg(&lp_script)
        .arg(commit)
        .output()
        .unwrap();
    assert_eq!(
        r_lp.status.code(),
        Some(0),
        "linux-02 A2–A5 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r_lp.stdout),
        String::from_utf8_lossy(&r_lp.stderr)
    );

    // --- linux-02 A6: node tools/release/docs.js ---
    let docs_js = root.join("tools").join("release").join("docs.js");
    for (plat, must_contain) in [
        ("linux", &["4.18", "glibc 2.28", "不用另装 OpenSSL"][..]),
        ("windows", &["Windows 10 1809", "Windows 11"][..]),
    ] {
        let d_out = dir.join(format!("docs_{plat}"));
        fs::create_dir_all(&d_out).unwrap();
        let rn = Command::new("node")
            .args([docs_js.to_str().unwrap(), d_out.to_str().unwrap(), "0.0.0", "test", plat])
            .output()
            .unwrap();
        assert_eq!(
            rn.status.code(),
            Some(0),
            "linux-02 A6 node docs.js {plat} 失败: {}",
            String::from_utf8_lossy(&rn.stderr)
        );
        let readme_txt = fs::read_to_string(d_out.join("README.md")).unwrap();
        for needle in must_contain {
            assert!(
                readme_txt.contains(needle),
                "linux-02 A6 {plat} README 应包含 `{needle}`:\n{readme_txt}"
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
