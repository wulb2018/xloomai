//! I2 换掉别的线语言侧测试：RO7（降级）与 RO8（XIR host.replace 校验）。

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
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_ro_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn i2_ro7_lowering_host_replace_and_v01_reject() {
    let dir = temp_dir("ro7");
    let src = dir.join("rep.x");
    fs::write(
        &src,
        r#"use std.upgrade

/// 工作接口。
pub interface W @1 {
    /// 跑。
    fn run() -> I64
}

/// 存储接口。
pub interface S @1 {
    /// 存。
    fn put(n: I64)
}

/// 主控线。
strand Main @1 {
    need w: W@1 optional
    need s: S@1 optional

    /// 在工具与循环里多处 replace，键序与源码一致。
    tool go(p1: String, p2: String) -> I64 uses reweave {
        const r1 = reweave {
            replace s with p2
            replace w with p1
        }
        var ok_n: I64 = match r1 {
            ok(_) => 1
            err(_) => 0
        }
        for i in 0..2 {
            const r2 = helper(p: p1)
            if match r2 {
                ok(_) => i >= 0
                err(_) => false
            } {
                set ok_n = ok_n + 1
            }
        }
        return ok_n
    }

    fn helper(p: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            replace w with p
        }
    }
}
"#,
    )
    .unwrap();

    // 1. xir 0.2 降级出 host.replace [s, w]（与源码次序一致）且通过 x xir
    let out02 = dir.join("out02");
    let r = Command::new(x_bin())
        .arg("lower")
        .arg(&src)
        .arg("--out")
        .arg(&out02)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x lower 0.2 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let xir_path = out02.join("rep.Main.xir");
    let xir_txt = fs::read_to_string(&xir_path).unwrap();
    assert!(
        xir_txt.contains("host.replace [s, w]"),
        "应按源码次序降级出 host.replace [s, w]:\n{xir_txt}"
    );
    assert!(
        xir_txt.contains("host.replace [w]"),
        "fn helper 应降级出 host.replace [w]:\n{xir_txt}"
    );
    let chk = Command::new(x_bin()).arg("xir").arg(&xir_path).output().unwrap();
    assert_eq!(chk.status.code(), Some(0), "降级产物应通过 x xir");

    // 2. --xir 0.1 报 X1101 且不崩溃
    let out01 = dir.join("out01");
    let r01 = Command::new(x_bin())
        .arg("lower")
        .arg(&src)
        .args(["--xir", "0.1", "--out"])
        .arg(&out01)
        .output()
        .unwrap();
    assert_eq!(r01.status.code(), Some(1));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&r01.stdout),
        String::from_utf8_lossy(&r01.stderr)
    );
    assert!(combined.contains("X1101"), "--xir 0.1 应报 X1101:\n{combined}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn i2_ro8_xir_host_replace_validation() {
    // 1. 单键与多键读入再打印不变
    let multi = r#"xir 0.2
unit "demo.Multi"

iface "demo.W" @1 {
    fn run() -> "I64"
}
iface "demo.S" @1 {
    fn put() -> "Unit"
}

strand "demo.Multi" @1 {
    state size 0 align 1
    weave @w frame 4 align 4
    need a "demo.W" @1 optional
    need b "demo.S" @1 optional
    tool go(p: "String") -> "I64" entry @go
}

func @w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @go(ptr) -> (i32) step call frame 72 align 8 {
b0(v0: ptr):
    v1 = load.ptr v0, 16
    v2 = iconst.i64 32
    v3 = padd v0, v2
    v4 = iconst.i64 56
    v5 = padd v0, v4
    v6 = host.replace [a, b], v1, v3, v5
    v7 = iconst.i32 0
    return v7
}
"#;
    let (u1, d1) = x_xir::check(multi);
    assert!(d1.is_empty(), "合法多键 host.replace 不应报错: {d1:?}");
    let printed = x_xir::print(&u1);
    let (u2, d2) = x_xir::check(&printed);
    assert!(d2.is_empty(), "打印再读入不应报错: {d2:?}");
    assert_eq!(x_xir::print(&u2), printed);

    // 2. xir 0.1 报 X1013
    let v01 = multi.replace("xir 0.2", "xir 0.1");
    let (_, d) = x_xir::check(&v01);
    assert!(d.iter().any(|x| x.code == "X1013"), "0.1 应报 X1013: {d:?}");

    // 3. 未知键报 X1003
    let bad_key = multi.replace("[a, b]", "[no_such]");
    let (_, d) = x_xir::check(&bad_key);
    assert!(d.iter().any(|x| x.code == "X1003"), "未知键应报 X1003: {d:?}");

    // 4. 重复键 / 非 optional 键 / 膜键 报 X1004
    let dup_key = multi.replace("[a, b]", "[a, a]");
    let (_, d) = x_xir::check(&dup_key);
    assert!(d.iter().any(|x| x.code == "X1004"), "重复键应报 X1004: {d:?}");

    let req_key = multi.replace("need a \"demo.W\" @1 optional", "need a \"demo.W\" @1");
    let (_, d) = x_xir::check(&req_key);
    assert!(d.iter().any(|x| x.code == "X1004"), "非 optional 键应报 X1004: {d:?}");

    // 5. 写在 entry 函数里报 X1009
    let in_entry = multi.replace(
        "func @go(ptr) -> (i32) step call frame 72 align 8 {",
        "func @go(ptr, ptr, ptr) -> (i32) entry {\n",
    );
    let in_entry = in_entry.replace("b0(v0: ptr):", "b0(v0: ptr, v10: ptr, v11: ptr):");
    let (_, d) = x_xir::check(&in_entry);
    assert!(d.iter().any(|x| x.code == "X1009"), "entry 函数应报 X1009: {d:?}");

    // 6. 空 [] 报语法错误
    let empty_keys = multi.replace("[a, b]", "[]");
    let (_, d) = x_xir::check(&empty_keys);
    assert!(!d.is_empty(), "空键列表 [] 应报语法错误");
}
