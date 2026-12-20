//! T3 C1(包) & C3 降级测试（跨平台）：标准库复制、泛型实例化、原生 extern 去重、零成本转换与 std.fs X1101。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_t3_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn t3_c1_package_can_use_std() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("c1_pkg");
    fs::write(dir.join("x.pack"), "pack demo_std @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"use std.math
use std.collections

/// 包内使用标准库。
strand PkgStd @1 {
    /// 计算最大值。
    tool run(a: I64, b: I64) -> I64 {
        const p = collections.pair(left: a, right: b)
        return math.max(a: p.left, b: p.right)
    }
}
"#,
    )
    .unwrap();

    let out = Command::new(&x).arg("check").arg(&dir).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "包内使用标准库应通过 x check:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t3_c3_lower_std_v01_and_v02_and_fs_x1101() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("c3_lower");
    let src = dir.join("std_use.x");
    fs::write(
        &src,
        r#"use std.math
use std.text
use std.time

/// 降级测试线。
strand StdLower @1 {
    /// 调用 X 函数、泛型函数、原生函数与零成本转换。
    tool run(s: String, c: Char) -> F64 {
        const joined = text.join(parts: ["a", s], sep: "-")
        const m1 = math.max(a: 1, b: 2)
        const m2 = math.max(a: "x", b: joined)
        const k = text.code(c)
        const d = time.from_ns(1000)
        const ns = time.to_ns(d)
        log("\{m1},\{m2},\{k},\{ns}")
        const f = text.parse_float("1.5") else {
            return 0.0
        }
        return math.sqrt(f) + math.sqrt(4.0) + math.abs(-1.0)
    }
}
"#,
    )
    .unwrap();

    for (tag, extra) in [("v02", vec![]), ("v01", vec!["--xir", "0.1"])] {
        let out_dir = dir.join(format!("out_{tag}"));
        let res = Command::new(&x)
            .arg("lower")
            .arg(&src)
            .arg("--out")
            .arg(&out_dir)
            .args(&extra)
            .output()
            .unwrap();
        assert_eq!(
            res.status.code(),
            Some(0),
            "{tag} x lower 失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr)
        );

        let xir_path = out_dir.join("std_use.StdLower.xir");
        let chk = Command::new(&x).arg("xir").arg(&xir_path).output().unwrap();
        assert_eq!(
            chk.status.code(),
            Some(0),
            "{tag} x xir 校验失败:\n{}",
            String::from_utf8_lossy(&chk.stderr)
        );

        let xir = fs::read_to_string(&xir_path).unwrap();
        // X 写的函数被复制进单元
        assert!(xir.contains("func @std.text.join("), "{tag} 应复制 @std.text.join:\n{xir}");
        // 泛型函数按实际类型分别实例化
        assert!(
            xir.contains("@std.math.max.") && xir.matches("func @std.math.max.").count() >= 2,
            "{tag} math.max 应按 I64 与 String 分别实例化:\n{xir}"
        );
        // 原生函数 extern 签名正确且只声明一次
        assert_eq!(
            xir.matches("extern func @native.math_sqrt(ptr, f64) -> (f64)").count(),
            1,
            "{tag} math.sqrt 调用两次应只声明一次 extern:\n{xir}"
        );
        assert_eq!(
            xir.matches("extern func @native.text_float_ok(ptr, ptr) -> (i8)").count(),
            1,
            "{tag} parse_float 应传递声明 @native.text_float_ok:\n{xir}"
        );
        // 零成本转换不生成 extern
        assert!(!xir.contains("@native.time_from_ns"), "{tag} time.from_ns 不应生成 extern");
        assert!(!xir.contains("@native.time_to_ns"), "{tag} time.to_ns 不应生成 extern");
        assert!(!xir.contains("@native.text_code"), "{tag} text.code 不应生成 extern");
    }

    // std.fs 仍报 X1101
    let fs_src = dir.join("use_fs.x");
    fs::write(
        &fs_src,
        "use std.fs\n/// s\nstrand S @1 {\n    /// t\n    tool f() {\n        const v = fs.read(\"a.txt\")\n        log(\"\\{v}\")\n    }\n}\n",
    )
    .unwrap();
    let fs_res = Command::new(&x)
        .arg("lower")
        .arg(&fs_src)
        .arg("--out")
        .arg(dir.join("fs_out"))
        .output()
        .unwrap();
    assert_ne!(fs_res.status.code(), Some(0));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&fs_res.stdout),
        String::from_utf8_lossy(&fs_res.stderr)
    );
    assert!(combined.contains("X1101"), "std.fs 降级应报 X1101，实际:\n{combined}");

    let _ = fs::remove_dir_all(&dir);
}
