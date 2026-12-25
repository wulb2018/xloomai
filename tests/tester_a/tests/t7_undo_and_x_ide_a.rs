//! T7 自动撤销/交换检查（UN1–UN3, UN7–UN8）与 I2-X（ide/x 编译检查 IX1）测试。

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_t7undo_{tag}_{}_{n}",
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
fn t7_undo_and_commutes_checks_un1_to_un3_un7_un8() {
    let dir = temp_dir("undo");
    fs::write(dir.join("x.pack"), "pack undoapp @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"/// 账本接口。
pub interface Ledger @1 {
    /// 正确可交换加。
    act good_add(n: I64) commutes
    /// 撤销少减 1 的错误 act（UN1）。
    act bad_undo(n: I64)
    /// 写错 commutes 的 act（撤销直接恢复旧快照，两次调用后交换失败 UN2）。
    act bad_commute(n: I64) -> I64 commutes
}

/// 账本线。
strand Bank @1 {
    /// 提供账本。
    give ledger: Ledger@1

    keep balance: I64 @1 = 100
    keep ops: I64 @1 = 0

    weave {
        provide ledger = self
    }

    act good_add(n: I64) commutes {
        forward {
            set balance = balance + n
            set ops = ops + 1
        }
        backward {
            set balance = balance - n
        }
    }

    act bad_undo(n: I64) {
        forward {
            set balance = balance + n
        }
        backward {
            set balance = balance - (n - 1)
        }
    }

    act bad_commute(n: I64) -> I64 commutes {
        forward {
            const old = balance
            set balance = balance + n
            return old
        }
        backward(old) {
            set balance = old
        }
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("undo_test.x"),
        r#"test "UN3 good_add passes undo and commutes" {
    const b = weave Bank
    do b.ledger.good_add(10)
    do b.ledger.good_add(20)
    expect true
}

test "UN1 bad_undo fails with undo reason" {
    const b = weave Bank
    do b.ledger.bad_undo(10)
    expect true
}

test "UN2 bad_commute fails with commutes reason on two calls" {
    const b = weave Bank
    const a1 = do b.ledger.bad_commute(10)
    const a2 = do b.ledger.bad_commute(20)
    expect a1 == 100 and a2 == 110
}
"#,
    )
    .unwrap();

    // UN8: x test --json 每项一行，分别检查 ok / undo / commutes
    let r = Command::new(x_bin())
        .args(["test", "--json", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(1),
        "应有 2 个失败测试:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let rows: Vec<Value> = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();

    let find_test = |needle: &str| {
        rows.iter()
            .find(|v| v.get("test").and_then(|x| x.as_str()).is_some_and(|s| s.contains(needle)))
            .unwrap_or_else(|| panic!("未找到测试 {needle}:\n{rows:?}"))
    };
    assert_eq!(find_test("UN3")["status"], "pass", "UN3 正确撤销且 ops 未在 backward 中出现不应误报");
    assert_eq!(find_test("UN1")["status"], "fail");
    assert_eq!(find_test("UN1")["reason"], "undo", "UN1 reason 应为 undo: {:?}", find_test("UN1"));
    assert_eq!(find_test("UN2")["status"], "fail");
    assert_eq!(find_test("UN2")["reason"], "commutes", "UN2 reason 应为 commutes: {:?}", find_test("UN2"));

    // UN7: x lower 产出的普通 XIR 中不含 field 行；手写 XIR 0.2 field 行往返通过，0.1 报 X1013
    let out = dir.join("out");
    let rl = Command::new(x_bin())
        .args(["lower", dir.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(rl.status.code(), Some(0));
    let xir = fs::read_to_string(out.join("undoapp.Bank.xir")).unwrap();
    assert!(!xir.contains("\n  field "), "UN7 普通 x lower 不应含 field 行");

    let xir_field = r#"xir 0.2
unit "u.S"
strand "u.S" @1 {
  state size 8 align 8
  field x "I64" at 0
  weave @u.S.weave frame 4 align 4
}
func @u.S.weave(ptr) -> (i32) step {
b0(v0: ptr):
  v1 = iconst.i32 0
  return v1
}
"#;
    let (u, d) = x_xir::check(xir_field);
    assert!(d.is_empty(), "UN7 合法 field 行应通过: {d:?}");
    assert!(x_xir::check(&x_xir::print(&u)).1.is_empty(), "UN7 打印往返应通过");
    let as01 = xir_field.replace("xir 0.2", "xir 0.1");
    assert!(
        x_xir::check(&as01).1.iter().any(|e| e.code == "X1013"),
        "UN7 xir 0.1 写 field 行应报 X1013"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn i2_x_ide_check_and_build_ix1() {
    let ide_x = workspace_root().join("ide").join("x");
    if !ide_x.exists() {
        return;
    }
    let r_chk = Command::new(x_bin())
        .args(["check", ide_x.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r_chk.status.code(),
        Some(0),
        "IX1 ide/x x check 失败:\n{}\n{}",
        String::from_utf8_lossy(&r_chk.stdout),
        String::from_utf8_lossy(&r_chk.stderr)
    );
    let out = temp_dir("ide_x_out");
    let r_bld = Command::new(x_bin())
        .args(["build", ide_x.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r_bld.status.code(),
        Some(0),
        "IX1 ide/x x build 失败:\n{}\n{}",
        String::from_utf8_lossy(&r_bld.stdout),
        String::from_utf8_lossy(&r_bld.stderr)
    );
    let xs_count = fs::read_dir(&out)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "xs"))
        .count();
    assert!(xs_count >= 1, "IX1 ide/x 应产出 .xs 镜像");
    let _ = fs::remove_dir_all(&out);
}
