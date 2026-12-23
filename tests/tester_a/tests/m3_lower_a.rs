//! M3 L9–L15 降级结构检查、命令行 `x lower` 与健壮性跨平台测试。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_m3_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn lower_single(name: &str, src: &str) -> (x_lower::Lowered, Vec<String>) {
    let dir = temp_dir(name);
    let file = dir.join(format!("{name}.x"));
    fs::write(&file, src).unwrap();
    let prog = x_sema::load_program(&[file.to_str().unwrap()]).unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        prog.report.diags.is_empty(),
        "源码应先通过 x check，实际诊断: {:?}",
        prog.report.diags
    );
    let out = x_lower::lower(&prog);
    assert!(
        out.invalid.is_empty(),
        "降级生成的 XIR 应全部合法，实际无效单元: {:?}",
        out.invalid
    );
    let printed: Vec<String> = out.units.iter().map(x_xir::print).collect();
    (out, printed)
}

#[test]
fn l09_strand_header_state_acts_writes_and_indirect_types() {
    let src = r#"record Inner {
    v: U16
}

record Outer {
    inner: Inner
    count: I64
}

/// 计数接口。
interface Counter @1 {
    fn get() -> I64
    act add(n: I64) -> I64 commutes
    act unused_act() -> Unit
}

/// 输出接口。
interface Reporter @1 {
    fn summary() -> Outer
}

/// 渲染膜。
membrane Engine @1 {
    from shared "Local\\l09_test"
    field fps: F32 at 0x00 read
    field mode: U8 at 0x04 write
    field unused_w: U8 at 0x08 write
}

/// 综合线。
strand Full @1 {
    need counter: Counter@1
    need eng: Engine@1
    /// 输出。
    give rep: Reporter@1

    keep saved: U8 = 3
    var total: I64 = 10

    weave {
        const prev = do counter.add(n: 1)
        set total = total + prev
        eng.mode <~ saved
        provide rep = self
    }

    fn summary() -> Outer {
        return Outer { inner: Inner { v: 1 }, count: total }
    }

    /// 普通工具。
    tool read_total() -> I64 {
        return total + counter.get()
    }

    /// 草稿工具。
    tool bump_preview(by: I64) -> Preview[I64] {
        draft {
            return total + by
        }
        apply(next_val) {
            set total = next_val
        }
    }
}
"#;
    let (out, printed) = lower_single("l09_full", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let strand_text = printed
        .iter()
        .find(|t| t.contains("strand \"l09_full.Full\""))
        .expect("应生成线单元");

    // 类型表含直接与间接自定义类型
    assert!(strand_text.contains("type \"l09_full.Inner\""));
    assert!(strand_text.contains("type \"l09_full.Outer\""));
    // act 与 write 只列出实际用到的成员/字段，不含 unused_act / unused_w
    assert!(strand_text.contains("act counter.add"));
    assert!(!strand_text.contains("act counter.unused_act"));
    assert!(strand_text.contains("write eng.mode"));
    assert!(!strand_text.contains("write eng.unused_w"));
    // 工具分别使用 entry 和 draft ... apply ...
    assert!(strand_text.contains("tool read_total") && strand_text.contains("entry @"));
    assert!(
        strand_text.contains("tool bump_preview")
            && strand_text.contains("draft @")
            && strand_text.contains("apply @")
    );
}

#[test]
fn l10_state_machine_wait_frame_growth_nested_during_and_no_migrate_fn() {
    let src_no_wait = r#"/// 无等待线。
strand NoWait @1 {
    weave {
        log("hi")
    }
}
"#;
    let src_with_wait = r#"/// 外层接口。
interface OuterDep @1 {
    fn ping() -> I64
}

/// 内层接口。
interface InnerDep @1 {
    fn pong(x: I64)
}

record S1 {
    n: I32
}

record S2 {
    n: I64
}

/// 带等待与嵌套 during 的线。
strand WithWait @2 {
    need outer: OuterDep@1 optional
    need inner: InnerDep@1 optional
    keep st: S2 = S2 { n: 0 }

    migrate st from S1 as old {
        return S2 { n: widen(old.n) }
    }

    weave {
        const a: I64 = 10
        const b: I64 = 20
        wait 50ms
        log("sum=\{a + b}")
    }

    during outer {
        during inner {
            inner.pong(x: 1)
        }
    }
}
"#;
    let (out1, _) = lower_single("l10_nowait", src_no_wait);
    let (out2, printed2) = lower_single("l10_wait", src_with_wait);
    let frame1 = out1.units[0].strand.as_ref().unwrap().weave.as_ref().unwrap().frame.size;
    let frame2 = out2.units[0].strand.as_ref().unwrap().weave.as_ref().unwrap().frame.size;
    assert!(
        frame2 > frame1,
        "跨 wait 存活的局部变量应使帧增大: frame1={frame1}, frame2={frame2}"
    );

    let text2 = &printed2[0];
    assert!(text2.contains("host.timer"), "wait 应生成 host.timer:\n{text2}");
    assert!(text2.contains("switch "), "有 wait 的 step 函数应按恢复点 switch:\n{text2}");
    assert!(
        text2.contains("@l10_wait.WithWait.during.outer.inner"),
        "嵌套 during 函数名应为 @线.during.外层.内层:\n{text2}"
    );
    assert!(
        !text2.contains("migrate"),
        "migrate 不应生成任何函数:\n{text2}"
    );
}

#[test]
fn l11_l12_provide_act_undo_fire_and_after_quiet() {
    let src = r#"choice SendErr {
    offline
}

/// 存储接口。
interface Store @1 {
    fn get() -> I64
    act add(delta: I64) -> I64 commutes
}

/// 邮件接口。
interface Mailer @1 {
    fn send(to: String) -> Result[String, SendErr] uses fire
    fn recall(id: String) uses fire
    fn ping(tag: String) uses fire
}

/// 综合线。
strand Svc @1 {
    need mail: Mailer@1
    /// 提供存储。
    give store: Store@1
    var val: I64 = 0

    weave {
        const x = do add(delta: 5)
        log("x=\{x}")
        provide store = self
    }

    fn get() -> I64 {
        return val
    }

    act add(delta: I64) -> I64 commutes {
        forward {
            set val = val + delta
            return val
        }
        backward(prev) {
            set val = prev - delta
        }
    }

    /// 发邮件并静默通知。
    tool notify(addr: String) -> Result[I64, SendErr] uses fire {
        fire mail.send(to: addr)?
            compensate mail.recall(id: it)
        fire mail.ping(tag: addr)
            compensate none
            after quiet
        return ok(1)
    }
}
"#;
    let (out, printed) = lower_single("l11_l12_svc", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let text = &printed[0];
    assert!(text.contains("host.provide store,"), "应生成 host.provide:\n{text}");
    assert!(text.contains(".get.entry("), "接口 fn 应生成 .entry:\n{text}");
    assert!(text.contains(".add.backward.entry("), "接口 act 应生成 .backward.entry:\n{text}");
    assert!(text.contains(".add.backward.undo("), "本地 do act 应生成 .backward.undo:\n{text}");
    assert!(text.contains("host.after_quiet "), "after quiet 应生成 host.after_quiet:\n{text}");
    assert!(text.contains(" thunk {"), "撤销/补偿/静默回调应为 thunk 函数:\n{text}");
}

#[test]
fn l13_l14_together_pay_trial_membrane_and_draft_report() {
    let src = r#"choice Err1 {
    bad
}

/// 模型接口。
interface Model @1 {
    fn ask(q: String) -> Result[String, Err1] uses pay
}

/// 共享膜。
membrane Mem @1 {
    from shared "Local\\l13_l14"
    field fps: F32 at 0x00 read
    field bias: F32 at 0x04 write
}

/// 线。
strand Worker @1 {
    need m: Model@1
    need mem: Mem@1

    weave {
        trial {
            mem.bias <~ 1.0
            require mem.fps >= 30.0
        } otherwise {
            log("undo")
        }
    }

    fn check_ok(n: I64) -> Result[I64, Err1] {
        if n < 0 {
            return err(Err1.bad)
        }
        return ok(n)
    }

    /// 扇出查询。
    tool fanout(qs: List[String]) -> Result[List[String], Err1 | OverBudget] uses pay {
        const res = together for q in qs limit 2 {
            (pay m.ask(q: q) within 500tok, 2s)?
        }
        return ok(res)
    }

    /// 草稿工具。
    tool preview_n(n: I64) -> Preview[I64] {
        draft {
            const v = check_ok(n: n)?
            return v
        }
        apply(v) {
            log("v=\{v}")
        }
    }
}
"#;
    let (out, printed) = lower_single("l13_l14_worker", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let text = &printed[0];
    assert!(text.contains("host.trial"), "应生成 host.trial:\n{text}");
    assert!(text.contains("host.field_write mem.bias"), "应生成 host.field_write:\n{text}");
    assert!(text.contains("host.field_read mem.fps"), "应生成 host.field_read:\n{text}");
    assert!(text.contains("host.together "), "应生成 host.together:\n{text}");
    assert!(text.contains(" branch {"), "together 应生成 branch 函数:\n{text}");
    assert!(text.contains("host.pay "), "pay 应生成 host.pay:\n{text}");
    assert!(text.contains(".preview_n.draft("), "草稿工具应生成 .draft:\n{text}");
    assert!(text.contains(".preview_n.apply("), "草稿工具应生成 .apply:\n{text}");
    assert!(text.contains("host.report "), "draft 中的 ? 应生成 host.report:\n{text}");
}

#[test]
fn l15_cli_lower_stdout_out_dir_check_error_and_x1101() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("l15_cli");
    let out_dir = dir.join("out");

    // 1. 合法文件：不写 --out 打印到 stdout；写 --out 生成 单元名.xir
    let ok_file = dir.join("okmod.x");
    fs::write(
        &ok_file,
        "/// 简单线。\nstrand Simple @1 {\n    weave {\n        log(\"ok\")\n    }\n}\n",
    )
    .unwrap();

    let p_stdout = Command::new(&bin)
        .args(["lower"])
        .arg(&ok_file)
        .output()
        .unwrap();
    assert_eq!(p_stdout.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&p_stdout.stdout);
    assert!(stdout.contains("xir 0.2") && stdout.contains("unit \"okmod.Simple\""));

    let p_out = Command::new(&bin)
        .args(["lower"])
        .arg(&ok_file)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(p_out.status.code(), Some(0));
    let written = out_dir.join("okmod.Simple.xir");
    assert!(written.exists(), "应写出文件 {:?}", written);

    // 2. 有检查错误时不降级、退出码 1
    let bad_check = dir.join("badcheck.x");
    fs::write(&bad_check, "fn f() {\n    const x: I64 = \"str\"\n}\n").unwrap();
    let p_bad = Command::new(&bin)
        .args(["lower"])
        .arg(&bad_check)
        .output()
        .unwrap();
    assert_eq!(p_bad.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&p_bad.stdout).contains("xir 0.1"));

    // 3. 有 X1101（--xir 0.1 下 reweave insert）时退出码 1，但单元照样生成
    let x1101_file = dir.join("has_reweave.x");
    fs::write(
        &x1101_file,
        "/// 升级线。\nstrand Up @1 {\n    fn go() uses reweave {\n        const r = reweave {\n            insert \"a.xs\"\n        }\n        log(\"\\{r}\")\n    }\n}\n",
    )
    .unwrap();
    let out_dir2 = dir.join("out_x1101");
    let p_x1101 = Command::new(&bin)
        .args(["lower", "--xir", "0.1"])
        .arg(&x1101_file)
        .args(["--out"])
        .arg(&out_dir2)
        .output()
        .unwrap();
    assert_eq!(p_x1101.status.code(), Some(1));
    assert!(
        out_dir2.join("has_reweave.Up.xir").exists(),
        "有 X1101 时单元也应照常生成"
    );

    let _ = fs::remove_dir_all(&dir);
}
