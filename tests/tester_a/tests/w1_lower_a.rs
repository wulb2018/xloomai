//! W1 V10（哪些函数是状态机）与 V12（撤销也是状态机）跨平台降级测试。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn x_bin() -> PathBuf {
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir.join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_w1l_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn lower_cli(tag: &str, src: &str, extra_args: &[&str]) -> (Option<i32>, String, String) {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir(tag);
    let file = dir.join(format!("{tag}.x"));
    fs::write(&file, src).unwrap();
    let out = Command::new(&x)
        .args(["lower"])
        .arg(&file)
        .args(extra_args)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

// --- V10: 哪些函数是状态机、--xir 参数校验、stateless ---

#[test]
fn v10_state_machine_classification_stateless_and_bad_xir_flag() {
    let x = x_bin();
    let dir = temp_dir("v10_bad_flag");
    let f = dir.join("ok.x");
    fs::write(&f, "fn f() -> I64 {\n    return 1\n}\n").unwrap();
    let bad = Command::new(&x)
        .args(["lower"])
        .arg(&f)
        .args(["--xir", "0.9"])
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(bad.status.code(), Some(2), "--xir 非法值应返回退出码 2");

    let src = r#"/// 外部服务。
interface Svc @1 {
    fn ask(q: String) -> String uses pay
    fn ping() -> I64
}

/// 暴露接口。
interface Api @1 {
    fn sync_op() -> I64
    fn async_op() -> I64
}

/// 无状态线（无 var/keep）。
strand StatelessS @1 {
    need svc: Svc@1
    /// 接口。
    give api: Api@1

    weave {
        provide api = self
    }

    fn sync_op() -> I64 {
        return 1
    }

    fn helper() -> I64 {
        return svc.ping()
    }

    fn async_op() -> I64 {
        return helper()
    }

    /// 不等待工具。
    tool fast() -> I64 {
        return sync_op()
    }

    /// 会等待工具（含 together 与 pay）。
    tool slow(q: String) -> Result[String, OverBudget] uses pay {
        const r = together {
            a: (pay svc.ask(q) within 100tok)?
            b: "plain"
        }
        return ok(r.a)
    }
}

/// 有状态线（有 var 字段，不应写 stateless）。
strand StatefulS @1 {
    var n: I64 = 0
    weave {
        set n = 1
    }
}
"#;
    let (code, stdout, stderr) = lower_cli("v10_cls", src, &["--xir", "0.2"]);
    assert_eq!(code, Some(0), "lower --xir 0.2 失败:\n{stderr}");

    // 拆分单元校验并逐项检查
    let parts: Vec<&str> = stdout.split("\n\n// ---").collect();
    assert!(!parts.is_empty());
    assert!(stdout.contains("xir 0.2"), "版本行应为 xir 0.2:\n{stdout}");
    assert!(
        stdout.contains("strand \"v10_cls.StatelessS\"") && stdout.contains("    stateless\n"),
        "无字段的线应含 stateless:\n{stdout}"
    );
    // 不等待成员仍是 entry，会等待成员是 step call 且有 .step (step local)
    assert!(stdout.contains(".sync_op.entry(") && stdout.contains(") -> (i32) entry {"));
    assert!(stdout.contains(".async_op.entry(") && stdout.contains("step call frame "));
    assert!(stdout.contains(".async_op.step(") && stdout.contains("step local frame "));
    assert!(stdout.contains(".fast.entry(") && stdout.contains(") -> (i32) entry {"));
    assert!(stdout.contains(".slow.entry(") && stdout.contains("step call frame "));
    // together 项会等待时分支是 step branch，pay 体是 step body
    assert!(stdout.contains("step branch frame "), "会等待的 together 应生成 step branch:\n{stdout}");
    assert!(stdout.contains("step body frame "), "状态机里的 pay 体应生成 step body:\n{stdout}");

    // StatefulS 不得有 stateless
    let stateful_idx = stdout.find("strand \"v10_cls.StatefulS\"").unwrap();
    let stateful_part = &stdout[stateful_idx..];
    let brace_end = stateful_part.find('}').unwrap();
    assert!(
        !stateful_part[..brace_end].contains("stateless"),
        "有字段的线不得写 stateless:\n{}",
        &stateful_part[..brace_end]
    );
}

// --- V12: 撤销、补偿、after quiet、backward、draft/apply 也是状态机；0.1 不变 ---

#[test]
fn v12_undo_compensate_quiet_backward_and_draft_state_machines() {
    let src = r#"/// 外部服务。
interface Svc @1 {
    fn ping() -> I64
    fn notify(msg: String) uses fire
    fn undo_notify(msg: String) uses fire
}

/// 带 act 的接口。
interface OpApi @1 {
    act wait_op(n: I64) -> I64
    act fast_op(n: I64) -> I64
}

/// 线。
strand UndoSM @1 {
    need svc: Svc@1
    /// 提供接口。
    give op: OpApi@1
    var x: I64 = 0

    fn do_plain() {
        log("plain")
    }

    fn undo_plain() {
        log("undo_plain")
    }

    fn do_wait() {
        log("\{svc.ping()}")
    }

    fn undo_wait() {
        log("\{svc.ping()}")
    }

    act wait_op(n: I64) -> I64 {
        forward {
            set x = x + n
            return x
        }
        backward(prev) {
            log("\{svc.ping()}")
            set x = prev - n
        }
    }

    act fast_op(n: I64) -> I64 {
        forward {
            set x = x + n
            return x
        }
        backward(prev) {
            set x = prev - n
        }
    }

    weave {
        do do_plain() undo undo_plain()
        do do_wait() undo undo_wait()
        const a = do wait_op(n: 1)
        const b = do fast_op(n: 2)
        log("\{a},\{b}")
        provide op = self
    }

    /// 会等待的 fire 与 after quiet。
    tool send_it() uses fire {
        fire svc.notify("a")
            compensate svc.undo_notify("a")
        fire svc.notify("b")
            compensate none
            after quiet
    }

    /// 会等待的草稿工具。
    tool slow_draft(n: I64) -> Preview[I64] {
        draft {
            return svc.ping() + n
        }
        apply(v) {
            log("\{svc.ping()}")
            set x = v
        }
    }

    /// 不等待的草稿工具。
    tool fast_draft(n: I64) -> Preview[I64] {
        draft {
            return x + n
        }
        apply(v) {
            set x = v
        }
    }
}
"#;
    // 1. xir 0.2
    let (code2, out2, err2) = lower_cli("v12_undo", src, &["--xir", "0.2"]);
    assert_eq!(code2, Some(0), "0.2 降级失败:\n{err2}");
    assert!(out2.contains("xir 0.2"));
    assert!(
        out2.contains(".wait_op.backward.step(") && out2.contains("step local frame "),
        "会等待的 backward 应生成 .backward.step (step local):\n{out2}"
    );
    assert!(
        out2.contains(".wait_op.backward.step.undo(") && out2.contains("step body frame "),
        "do wait_op 登记的撤销应为 .backward.step.undo (step body):\n{out2}"
    );
    assert!(
        out2.contains(".wait_op.backward.entry(") && out2.contains("step call frame "),
        "接口提供的 wait_op.backward.entry 应为 step call:\n{out2}"
    );
    assert!(
        out2.contains(".fast_op.backward.undo(") && out2.contains(") -> (i32) thunk {"),
        "不等待的 fast_op.backward.undo 应仍为 thunk:\n{out2}"
    );
    assert!(
        out2.contains(".slow_draft.draft(") && out2.contains(".slow_draft.apply("),
        "应生成 slow_draft.draft 和 .apply"
    );
    assert!(
        out2.contains(".fast_draft.draft(ptr, ptr, ptr) -> (i32) entry"),
        "不等待的 fast_draft.draft 应仍为 entry:\n{out2}"
    );

    // 2. xir 0.1：保持旧写法，不含 step call / step body / step local
    let (code1, out1, err1) = lower_cli("v12_undo_v1", src, &["--xir", "0.1"]);
    assert_eq!(code1, Some(0), "0.1 降级失败:\n{err1}");
    assert!(out1.contains("xir 0.1"));
    assert!(!out1.contains("step call") && !out1.contains("step body") && !out1.contains("step local"));
}
