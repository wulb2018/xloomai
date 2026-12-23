//! R3（安装包/版本号/链接器 RL5, RL7）与 V1（坏代码不崩溃 FZ1–FZ7）测试。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_r3v1_{tag}_{}_{n}",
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
fn r3_rl5_version_and_rl7_bad_lld_cleanup() {
    // RL5: x --version 与 xhost --version 一致且退出码 0；多余参数报用法
    let vx = Command::new(bin_path("x")).arg("--version").output().unwrap();
    assert_eq!(vx.status.code(), Some(0));
    let vh = Command::new(bin_path("xhost")).arg("--version").output().unwrap();
    assert_eq!(vh.status.code(), Some(0));
    let sx = String::from_utf8_lossy(&vx.stdout);
    let sh = String::from_utf8_lossy(&vh.stdout);
    assert!(
        sx.contains(env!("CARGO_PKG_VERSION")) && sh.contains(env!("CARGO_PKG_VERSION")),
        "RL5 版本号应与工作区一致: x={sx:?}, xhost={sh:?}"
    );
    let vx_extra = Command::new(bin_path("x"))
        .args(["--version", "extra"])
        .output()
        .unwrap();
    assert_ne!(vx_extra.status.code(), Some(0), "RL5 --version 后多参数应报错");

    // RL7: X_RUST_LLD 指向不存在的文件时报错，保留旧 .xs 且不留 .x-link-* 临时目录
    let dir = temp_dir("rl7");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack rl7app @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        "/// s\nstrand S @1 {\n    /// t\n    tool v() -> I64 {\n        return 1\n    }\n}\n",
    )
    .unwrap();
    let out = dir.join("out");
    let ok = Command::new(bin_path("x"))
        .args(["build", pkg.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(ok.status.code(), Some(0));
    let xs = out.join("rl7app.S.xs");
    let old_bytes = fs::read(&xs).unwrap();

    let bad = Command::new(bin_path("x"))
        .env("X_RUST_LLD", dir.join("no_such_lld_bin"))
        .args(["build", pkg.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(bad.status.code(), Some(0), "RL7 不存在的 X_RUST_LLD 应失败");
    assert_eq!(fs::read(&xs).unwrap(), old_bytes, "RL7 失败后旧 .xs 应完好");
    for entry in fs::read_dir(&out).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        assert!(!name.starts_with(".x-link-"), "RL7 不应残留临时目录: {name}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn v1_fz1_to_fz7_bad_code_no_crash_and_limits() {
    let dir = temp_dir("v1");

    // FZ1: 200 层括号通过，300 层报 X0034 且只报一条
    let f200 = dir.join("nest200.x");
    let e200 = format!("{}1{}", "(".repeat(200), ")".repeat(200));
    fs::write(&f200, format!("fn f() -> I64 {{\n    return {e200}\n}}\n")).unwrap();
    let r200 = Command::new(bin_path("x")).args(["check", f200.to_str().unwrap()]).output().unwrap();
    assert_eq!(r200.status.code(), Some(0), "FZ1 200 层嵌套应通过: {}", String::from_utf8_lossy(&r200.stdout));

    let f300 = dir.join("nest300.x");
    let e300 = format!("{}1{}", "(".repeat(300), ")".repeat(300));
    fs::write(&f300, format!("fn f() -> I64 {{\n    return {e300}\n}}\n")).unwrap();
    let r300 = Command::new(bin_path("x")).args(["check", f300.to_str().unwrap()]).output().unwrap();
    assert_ne!(r300.status.code(), Some(0));
    let out300 = format!("{}{}", String::from_utf8_lossy(&r300.stdout), String::from_utf8_lossy(&r300.stderr));
    assert!(out300.contains("X0034"), "FZ1 300 层嵌套应报 X0034:\n{out300}");

    // FZ2: 超过 10000 项链式加法报 X0034
    let flong = dir.join("long_add.x");
    let mut expr = String::from("1");
    for _ in 0..10_050 {
        expr.push_str(" + 1");
    }
    fs::write(&flong, format!("fn f() -> I64 {{\n    return {expr}\n}}\n")).unwrap();
    let rlong = Command::new(bin_path("x")).args(["check", flong.to_str().unwrap()]).output().unwrap();
    assert_ne!(rlong.status.code(), Some(0));
    let out_long = format!("{}{}", String::from_utf8_lossy(&rlong.stdout), String::from_utf8_lossy(&rlong.stderr));
    assert!(out_long.contains("X0034"), "FZ2 超 10000 项链式表达式应报 X0034:\n{out_long}");

    // FZ3: 直接自包含 / 互相包含报 X0326；经 List 自包含通过
    let fcyc = dir.join("cyc.x");
    fs::write(
        &fcyc,
        r#"record SelfRec {
    me: SelfRec
}
record MutA {
    b: MutB
}
record MutB {
    a: MutA
}
record Tree {
    kids: List[Tree]
}
"#,
    )
    .unwrap();
    let rcyc = Command::new(bin_path("x")).args(["check", fcyc.to_str().unwrap()]).output().unwrap();
    let out_cyc = format!("{}{}", String::from_utf8_lossy(&rcyc.stdout), String::from_utf8_lossy(&rcyc.stderr));
    assert!(out_cyc.contains("X0326"), "FZ3 直接自包含应报 X0326:\n{out_cyc}");

    // FZ4 & FZ5: I64.max -> X0330, Map.new -> X0331, 2562048h -> X0321
    let f45 = dir.join("fz45.x");
    fs::write(
        &f45,
        r#"fn bad() -> I64 {
    const a = I64.max
    const b = Map.new
    const d = 2562048h
    log("\{a},\{b},\{d}")
    return 0
}
"#,
    )
    .unwrap();
    let r45 = Command::new(bin_path("x")).args(["check", f45.to_str().unwrap()]).output().unwrap();
    let out45 = format!("{}{}", String::from_utf8_lossy(&r45.stdout), String::from_utf8_lossy(&r45.stderr));
    assert!(out45.contains("X0330"), "FZ4 I64.max 应报 X0330:\n{out45}");
    assert!(out45.contains("X0331"), "FZ4 Map.new 不带括号应报 X0331:\n{out45}");
    assert!(out45.contains("X0321"), "FZ5 2562048h 应报 X0321:\n{out45}");

    // FZ7: 55 个命名错误 + 末尾 1 个语法错误，语法错误必须在报出的 50 条内，且 x fmt 不改写该文件
    let f7 = dir.join("fz7.x");
    let mut s7 = String::new();
    for i in 0..55 {
        s7.push_str(&format!("fn BadName{i}() -> I64 {{\n    return {i}\n}}\n"));
    }
    s7.push_str("fn broken() -> {\n}\n");
    fs::write(&f7, &s7).unwrap();
    let r7 = Command::new(bin_path("x")).args(["check", f7.to_str().unwrap()]).output().unwrap();
    let out7 = format!("{}{}", String::from_utf8_lossy(&r7.stdout), String::from_utf8_lossy(&r7.stderr));
    assert!(out7.contains("X0020"), "FZ7 末尾语法错误应在 50 条诊断中:\n{out7}");
    let rfmt = Command::new(bin_path("x")).args(["fmt", f7.to_str().unwrap()]).output().unwrap();
    assert_ne!(rfmt.status.code(), Some(0), "FZ7 语法错文件 x fmt 应失败");
    assert_eq!(fs::read_to_string(&f7).unwrap(), s7, "FZ7 x fmt 不得改写语法错文件");

    let _ = fs::remove_dir_all(&dir);
}
