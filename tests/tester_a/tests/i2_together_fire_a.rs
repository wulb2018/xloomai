//! I2 测试：together 里的 fire 与两个旧缺陷回归（TF5、TF6、TF8、TF9、TF10）。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_tf_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- TF5, TF6, TF8, TF9: 并发计时、limit、失败取消与逆序补偿、it 不变空、const x = fire f()? 不变空 ---

#[test]
fn i2_tf5_tf6_tf8_tf9_together_fire_and_non_empty_compensation_it() {
    let x = x_bin();
    let dir = temp_dir("tf5689");
    fs::write(dir.join("x.pack"), "pack tfpkg @1.0.0\n").unwrap();

    fs::write(
        dir.join("main.x"),
        r#"use std.time

/// 记录载荷（TF8 测记录类型 it）。
pub record Receipt {
    /// 单号。
    id: String
    /// 金额。
    amount: I64
}

/// 选择载荷（TF8 测选择类型 it）。
pub choice Token {
    /// 字符串票据。
    ticket(code: String)
    /// 数字票据。
    num(v: I64)
}

/// 支付接口。
pub interface Bank @1 {
    /// 延迟返回字符串单号；fail_it 为 true 时返回 err。
    fn pay_str(tag: String, delay: Duration, fail_it: Bool) -> Result[String, String] uses fire
    /// 返回记录单号。
    fn pay_rec(id: String, amount: I64) -> Result[Receipt, String] uses fire
    /// 返回列表。
    fn pay_list(xs: List[I64]) -> Result[List[I64], String] uses fire
    /// 返回选择。
    fn pay_choice(code: String) -> Result[Token, String] uses fire
    /// 退款记录日志。
    fn refund(note: String) uses fire
    /// 读取已记录的退款列表。
    fn refunds() -> List[String]
}

/// 假银行提供方。
strand MockBank @1 {
    /// 提供银行接口。
    give bank: Bank@1
    var log_refunds: List[String] = []

    weave {
        provide bank = self
    }

    fn pay_str(tag: String, delay: Duration, fail_it: Bool) -> Result[String, String] uses fire {
        wait(delay)
        if fail_it {
            return err("err:\{tag}")
        }
        return ok("ok:\{tag}")
    }

    fn pay_rec(id: String, amount: I64) -> Result[Receipt, String] uses fire {
        return ok(Receipt { id: id, amount: amount })
    }

    fn pay_list(xs: List[I64]) -> Result[List[I64], String] uses fire {
        return ok(xs)
    }

    fn pay_choice(code: String) -> Result[Token, String] uses fire {
        return ok(Token.ticket(code: code))
    }

    fn refund(note: String) uses fire {
        log_refunds.push(copy(note))
    }

    /// 读取已记录的退款列表。
    tool refunds() -> List[String] {
        return log_refunds
    }
}

/// 业务线：覆盖 TF5/TF6/TF8/TF9。
strand Shop @1 {
    need bank: Bank@1

    /// TF5: 3 项各等 1s 共 1s；limit 2 四项共 2s；顺序保持且成功失败互不影响。
    tool test_parallel() -> List[I64] uses fire {
        const t0 = time.monotonic()
        const r1 = together {
            a: fire bank.pay_str(tag: "a", delay: 1s, fail_it: false)
                compensate none
            b: fire bank.pay_str(tag: "b", delay: 1s, fail_it: true)
                compensate none
            c: fire bank.pay_str(tag: "c", delay: 1s, fail_it: false)
                compensate none
        }
        const d1 = time.to_ns(time.monotonic() - t0) / 1_000_000

        const t1 = time.monotonic()
        const r2 = together for tag in ["1", "2", "3", "4"] limit 2 {
            fire bank.pay_str(tag: tag, delay: 1s, fail_it: false)
                compensate none
        }
        const d2 = time.to_ns(time.monotonic() - t1) / 1_000_000
        var order_ok: I64 = 0
        if r2[0] == ok("ok:1") and r2[3] == ok("ok:4") and r1.b == err("err:b") {
            set order_ok = 1
        }
        return [d1, d2, order_ok]
    }

    /// TF6 & TF8: together 里一项 ? 失败 -> 取消未完成项，已完成项按逆序补偿且 it 完整非空。
    tool test_together_rollback() -> Result[String, String] uses fire {
        const r = together {
            fast1: fire bank.pay_str(tag: "f1", delay: 10ms, fail_it: false)?
                compensate bank.refund(note: "tf6:\{it}")
            fast2: fire bank.pay_str(tag: "f2", delay: 20ms, fail_it: false)?
                compensate bank.refund(note: "tf6:\{it}")
            boom: fire bank.pay_str(tag: "boom", delay: 50ms, fail_it: true)?
                compensate bank.refund(note: "tf6:\{it}")
            slow: fire bank.pay_str(tag: "slow", delay: 500ms, fail_it: false)?
                compensate bank.refund(note: "tf6:\{it}")
        }
        return ok(r.fast1)
    }

    /// TF8: trial 失败时，fire f()? 的补偿拿到完整的 String、Record、List、Choice 的 it。
    tool test_trial_it_types() -> Result[Bool, String] uses fire {
        trial {
            const s = fire bank.pay_str(tag: "str1", delay: 0ms, fail_it: false)?
                compensate bank.refund(note: "str:\{it}")
            const rec = fire bank.pay_rec(id: "r99", amount: 77)?
                compensate bank.refund(note: "rec:\{it.id}:\{it.amount}")
            const xs = fire bank.pay_list(xs: [10, 20, 30])?
                compensate bank.refund(note: "list:\{it.len()}:\{it[1]}")
            const tok = fire bank.pay_choice(code: "tk5")?
                compensate bank.refund(note: match it {
                    Token.ticket(code) => "ch:\{code}"
                    Token.num(v) => "num:\{v}"
                })
            if s.len() > 0 and rec.amount > 0 and xs.len() > 0 {
                // 触发 trial 回滚
                require false
            }
            const ok_tok = match tok {
                Token.ticket(_) => true
                Token.num(_) => false
            }
            if not ok_tok {
                require false
            }
        } otherwise {
            return ok(true)
        }
        return ok(false)
    }

    /// TF9: const x = fire f()? 之后在 together / compensate / after quiet 里使用 x 值正确。
    tool test_tf9_const_x() -> Result[String, String] uses fire {
        const x = fire bank.pay_str(tag: "order42", delay: 0ms, fail_it: false)?
            compensate none
        const r = together {
            a: fire bank.pay_str(tag: x, delay: 0ms, fail_it: false)?
                compensate bank.refund(note: "use_x:\{x}")
            b: fire bank.pay_str(tag: "fail_b", delay: 10ms, fail_it: true)?
                compensate none
        }
        return ok(r.a)
    }
}
"#,
    )
    .unwrap();

    fs::write(
        dir.join("main_test.x"),
        r#"test "TF5 parallel timing and limit 2" {
    const b = weave MockBank
    const s = weave Shop
    const res = fire s.test_parallel()
        compensate none
    expect res[0] == 1000
    expect res[1] == 2000
    expect res[2] == 1
    // 全部成功/未写 ? 时不触发任何补偿
    expect b.refunds().len() == 0
}

test "TF6 together ? failure cancels slow and compensates in reverse with exact it" {
    const b = weave MockBank
    const s = weave Shop
    const res = fire s.test_together_rollback()
        compensate none
    expect res == err("err:boom")
    const rfs = b.refunds()
    expect rfs.len() == 2
    expect rfs[0] == "tf6:ok:f2"
    expect rfs[1] == "tf6:ok:f1"
}

test "TF8 trial rollback compensation receives exact String/Record/List/Choice it" {
    const b = weave MockBank
    const s = weave Shop
    const res = fire s.test_trial_it_types()
        compensate none
    expect res == ok(true)
    const rfs = b.refunds()
    expect rfs.len() == 4
    expect rfs[0] == "ch:tk5"
    expect rfs[1] == "list:3:20"
    expect rfs[2] == "rec:r99:77"
    expect rfs[3] == "str:ok:str1"
}

test "TF9 const x = fire f()? keeps exact value in together and compensate" {
    const b = weave MockBank
    const s = weave Shop
    const res = fire s.test_tf9_const_x()
        compensate none
    expect res == err("err:fail_b")
    const rfs = b.refunds()
    expect rfs.len() == 1
    expect rfs[0] == "use_x:ok:order42"
}
"#,
    )
    .unwrap();

    let r = Command::new(&x).arg("test").arg(&dir).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "TF5/TF6/TF8/TF9 x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- TF10: 包里别的文件（或间接依赖）有错时，check a.x 通过，但 lower/build/tools/test 必须报错停下且不产出文件 ---

#[test]
fn i2_tf10_hidden_errors_in_sibling_and_transitive_dep_block_output() {
    let x = x_bin();
    let dir = temp_dir("tf10");

    // 1. 同包 a.x 无错，b.x 有类型错和名字错
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack tf10 @1.0.0\n").unwrap();
    let a_x = pkg.join("a.x");
    fs::write(
        &a_x,
        "/// 好线。\nstrand Good @1 {\n    /// 工具。\n    tool ok_val() -> I64 {\n        return 42\n    }\n}\n",
    )
    .unwrap();
    fs::write(
        pkg.join("b.x"),
        "fn broken() -> I64 {\n    return no_such_var + \"bad\"\n}\n",
    )
    .unwrap();

    // x check a.x 照旧没有错误（只报请求文件的错）
    let rc = Command::new(&x).arg("check").arg(&a_x).output().unwrap();
    assert_eq!(
        rc.status.code(),
        Some(0),
        "x check a.x 应照旧通过:\n{}",
        String::from_utf8_lossy(&rc.stdout)
    );

    // x lower a.x / x build a.x / x tools a.x / x test 全部非 0 退出、指出 b.x、不产出文件
    let out_lower = dir.join("out_lower");
    let rl = Command::new(&x)
        .arg("lower")
        .arg(&a_x)
        .arg("--out")
        .arg(&out_lower)
        .output()
        .unwrap();
    assert_ne!(rl.status.code(), Some(0), "x lower a.x 应因 b.x 有错而失败");
    assert!(
        !out_lower.exists() || fs::read_dir(&out_lower).unwrap().next().is_none(),
        "失败时不应产出 xir 文件"
    );

    let out_build = dir.join("out_build");
    let rb = Command::new(&x)
        .arg("build")
        .arg(&a_x)
        .arg("--out")
        .arg(&out_build)
        .output()
        .unwrap();
    assert_ne!(rb.status.code(), Some(0), "x build a.x 应因 b.x 有错而失败");
    let b_msg = format!(
        "{}{}",
        String::from_utf8_lossy(&rb.stdout),
        String::from_utf8_lossy(&rb.stderr)
    );
    assert!(b_msg.contains("b.x"), "应指出 b.x 的错误:\n{b_msg}");
    assert!(
        !out_build.exists() || fs::read_dir(&out_build).unwrap().next().is_none(),
        "失败时不应产出镜像文件"
    );

    let rt = Command::new(&x).arg("tools").arg(&a_x).output().unwrap();
    assert_ne!(rt.status.code(), Some(0), "x tools a.x 应因 b.x 有错而失败");

    let rtest = Command::new(&x).arg("test").arg(&pkg).output().unwrap();
    assert_ne!(rtest.status.code(), Some(0), "x test 应因 b.x 有错而失败");

    // 2. 间接依赖（root -> mid -> leaf）里的 leaf 有错，x build root/a.x 同样报错停下
    let leaf = dir.join("leaf");
    let mid = dir.join("mid");
    let root = dir.join("root");
    for d in [&leaf, &mid, &root] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(leaf.join("x.pack"), "pack leaf @1.0.0\n").unwrap();
    fs::write(
        leaf.join("lib.x"),
        "/// 坏叶子。\npub fn bad_leaf() -> I64 {\n    return \"wrong_type\"\n}\n",
    )
    .unwrap();
    fs::write(
        mid.join("x.pack"),
        "pack mid @1.0.0\ndepend leaf @1.0.0 from path \"../leaf\"\n",
    )
    .unwrap();
    fs::write(mid.join("lib.x"), "/// 中间。\npub fn ok_mid() -> I64 {\n    return 1\n}\n").unwrap();
    fs::write(
        root.join("x.pack"),
        "pack root @1.0.0\ndepend mid @1.0.0 from path \"../mid\"\n",
    )
    .unwrap();
    let root_a = root.join("a.x");
    fs::write(
        &root_a,
        "/// 根线。\nstrand Root @1 {\n    /// 工具。\n    tool v() -> I64 {\n        return 1\n    }\n}\n",
    )
    .unwrap();
    let out_trans = dir.join("out_trans");
    let rtr = Command::new(&x)
        .arg("build")
        .arg(&root_a)
        .arg("--out")
        .arg(&out_trans)
        .output()
        .unwrap();
    assert_ne!(
        rtr.status.code(),
        Some(0),
        "间接依赖 leaf 有错时 x build 应失败"
    );
    assert!(
        !out_trans.exists() || fs::read_dir(&out_trans).unwrap().next().is_none(),
        "间接依赖有错时不应产出镜像"
    );

    let _ = fs::remove_dir_all(&dir);
}
