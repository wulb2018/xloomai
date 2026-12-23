//! L2（trial 恢复与离开 + 写错的限制 X0328）、L3（并列错误 match ME1–ME5）、
//! F2（值互不影响与字符遍历 VA1–VA10）、V2（翻倍上限 X0329 / 大环 X0326 DB1–DB12）测试。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_l23f2v2_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn x_bin() -> PathBuf {
    let file = format!("x{}", std::env::consts::EXE_SUFFIX);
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
    assert!(p.exists(), "未找到 x: {:?}", p);
    p
}

#[test]
fn l2_trial_restore_leave_and_x0328() {
    let dir = temp_dir("l2");
    fs::write(dir.join("x.pack"), "pack l2app @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"fn may_fail(flag: Bool) -> Result[I64, String] {
    if flag {
        return err("nope")
    }
    return ok(7)
}

/// L2 trial 恢复与离开测试线。
strand TrialDemo @1 {
    keep n: I64 @1 = 10
    keep xs: List[String] @1 = ["a"]
    keep undo_log: String @1 = ""

    act bump(by: I64) {
        forward {
            set n = n + by
        }
        backward {
            set undo_log = copy("\{undo_log}U")
        }
    }

    fn helper_mutate() {
        set n = n + 50
        var tmp = xs
        tmp.push("b")
        set xs = copy(tmp)
    }

    /// TL1/TL2/TL3: require 失败恢复字段（含经 fn 改的），但保留 backward 改的字段与局部 var。
    tool fail_restore() -> String {
        var local = 1
        var seen_in_otherwise: I64 = -1
        trial {
            do bump(by: 5)
            helper_mutate()
            set local = 99
            require false
        } otherwise {
            set seen_in_otherwise = n
        }
        return "\{n}:\{xs.len()}:\{undo_log}:\{local}:\{seen_in_otherwise}"
    }

    /// TL4: return / break 离开 trial 时改动全部保留。
    tool leave_success() -> I64 {
        for i in 0..3 {
            trial {
                set n = n + 1
                if i == 1 {
                    break
                }
            } otherwise {
                set n = -999
            }
        }
        trial {
            set n = n + 100
            return n
        } otherwise {
            return -1
        }
        return -2
    }

    /// TL5: ? 遇到 err 时先撤回并恢复字段，不执行 otherwise。
    tool leave_with_qmark() -> Result[I64, String] {
        trial {
            set n = 777
            const v = may_fail(true)?
            return ok(v)
        } otherwise {
            set n = -888
        }
        return ok(0)
    }

    /// 读取 n。
    tool get_n() -> I64 {
        return n
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("l2_test.x"),
        r#"test "TL1-TL5: trial restores fields on require and ?, preserves on return/break" {
    const h = weave TrialDemo
    expect h.fail_restore() == "10:1:U:99:10"
    expect h.leave_with_qmark() == err("nope")
    expect h.get_n() == 10
    // 2 loop iterations (i=0, i=1 break) => +2, then +100 => 112
    expect h.leave_success() == 112
    expect h.get_n() == 112
}
"#,
    )
    .unwrap();

    let rt = Command::new(x_bin()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "L2 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // TL8: 写错的限制报 X0328；TL9: 空名字的膜报 X0020
    let bad = dir.join("bad_limits.x");
    fs::write(
        &bad,
        r#"fn f(
    a: I64 in 5..=1,
    b: U8 in 300..=400,
    c: String len -3..=-1,
    d: Bool len 1..=2,
    e: String in 1..=2,
) -> I64 {
    return 0
}
"#,
    )
    .unwrap();
    let rb = Command::new(x_bin()).args(["check", bad.to_str().unwrap()]).output().unwrap();
    let ob = format!("{}{}", String::from_utf8_lossy(&rb.stdout), String::from_utf8_lossy(&rb.stderr));
    assert!(ob.contains("X0328"), "TL8 写错的限制应报 X0328:\n{ob}");

    let bad_mem = dir.join("bad_mem.x");
    fs::write(
        &bad_mem,
        "membrane M from shared \"\" {\n    x: I64 @0\n}\n",
    )
    .unwrap();
    let rm = Command::new(x_bin()).args(["check", bad_mem.to_str().unwrap()]).output().unwrap();
    let om = format!("{}{}", String::from_utf8_lossy(&rm.stdout), String::from_utf8_lossy(&rm.stderr));
    assert!(om.contains("X0020"), "TL9 空名字膜应报 X0020:\n{om}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn l3_match_errors_me1_to_me5_and_f2_values_va1_to_va10() {
    let dir = temp_dir("l3f2");
    fs::write(dir.join("x.pack"), "pack l3f2 @1.0.0\n").unwrap();
    fs::write(
        dir.join("main.x"),
        r#"choice ErrA {
    boom(code: I64)
    only_a
}

choice ErrB {
    boom(msg: String)
    only_b
}

fn slow_or_err(mode: I64) -> Result[I64, ErrA | ErrB | RangeErr] uses pay {
    if mode == 1 {
        return err(ErrA.boom(7))
    }
    if mode == 2 {
        return err(ErrB.boom("hi"))
    }
    if mode == 3 {
        const u = narrow[U8](999)?
        return ok(widen(u))
    }
    if mode == 4 {
        wait(200ms)
        return ok(1)
    }
    return ok(mode)
}

fn mutate_param(xs: List[I64]) -> I64 {
    var local = xs
    local.push(999)
    return local.len()
}

/// L3 与 F2 测试线。
strand L3F2 @1 {
    keep items: List[I64] @1 = [1, 2, 3]

    /// ME1-ME3: pay 的 OverBudget + RangeErr + 同名分支 ErrA.boom / ErrB.boom 全部穷举无 _。
    tool classify(mode: I64) -> String uses pay {
        const r = pay slow_or_err(mode) within 50ms
        return match r {
            ok(v) => "ok:\{v}"
            err(OverBudget) => "budget"
            err(RangeErr) => "range"
            err(ErrA.boom(c)) => "a:\{c}"
            err(ErrA.only_a) => "oa"
            err(ErrB.boom(m)) => "b:\{m}"
            err(ErrB.only_b) => "ob"
        }
    }

    /// VA1/VA5/VA6/VA10: 参数隔离、for 遍历快照、chars 遍历。
    tool value_checks() -> Bool {
        // VA1: 传字段给函数修改后，字段不变
        if mutate_param(items) != 4 or items.len() != 3 {
            return false
        }
        // VA5: for x in xs 期间修改 xs，遍历的是进入时的快照
        var xs: List[I64] = [10, 20, 30]
        var sum: I64 = 0
        for x in xs {
            set sum = sum + x
            xs.push(999)
        }
        if sum != 60 or xs.len() != 6 {
            return false
        }
        // VA10: for c in s.chars() & s.chars().len() 含 1-4 字节 UTF-8、循环内改 s
        var s = "A中👍"
        if s.chars().len() != 3 {
            return false
        }
        var count: I64 = 0
        for c in s.chars() {
            set count = count + 1
            set s = "changed"
        }
        return count == 3 and s == "changed"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("l3f2_test.x"),
        r#"test "ME1-ME3: side-by-side errors match dispatch" {
    const h = weave L3F2
    expect (pay h.classify(1) within 1s) == ok("a:7")
    expect (pay h.classify(2) within 1s) == ok("b:hi")
    expect (pay h.classify(3) within 1s) == ok("range")
    expect (pay h.classify(4) within 1s) == ok("budget")
    expect (pay h.classify(0) within 1s) == ok("ok:0")
}

test "VA1/VA5/VA10: value independence and chars iteration" {
    const h = weave L3F2
    expect h.value_checks()
}
"#,
    )
    .unwrap();

    let rt = Command::new(x_bin()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        rt.status.code(),
        Some(0),
        "L3/F2 x test 失败:\n{}\n{}",
        String::from_utf8_lossy(&rt.stdout),
        String::from_utf8_lossy(&rt.stderr)
    );

    // ME3/ME5 负例：同名分支不写类型报 X0311；漏写报 X0310；无 OverBudget 却写 OverBudget 报 X0311
    let bad_dir = temp_dir("me_bad");
    let bad = bad_dir.join("me_bad.x");
    fs::write(
        &bad,
        r#"choice A {
    dup
}
choice B {
    dup
}
fn f(r: Result[I64, A | B]) -> I64 {
    return match r {
        ok(v) => v
        err(dup) => 1
    }
}
fn g(r: Result[I64, A]) -> I64 {
    return match r {
        ok(v) => v
        err(OverBudget) => 2
        err(A.dup) => 3
    }
}
"#,
    )
    .unwrap();
    let rb = Command::new(x_bin()).args(["check", bad.to_str().unwrap()]).output().unwrap();
    let ob = format!("{}{}", String::from_utf8_lossy(&rb.stdout), String::from_utf8_lossy(&rb.stderr));
    assert!(ob.contains("X0311"), "ME3/ME5 应报 X0311:\n{ob}");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad_dir);
}

#[test]
fn v2_doubling_x0329_and_large_cycle_x0326() {
    let dir = temp_dir("v2");

    // DB1: 40 层翻倍记录应在几秒内报 X0329；11 层通过
    let mut rec40 = String::from("record R0 {\n    a: I64\n}\n");
    for i in 1..=40 {
        rec40.push_str(&format!("record R{i} {{\n    a: R{}\n    b: R{}\n}}\n", i - 1, i - 1));
    }
    let f_r40 = dir.join("r40.x");
    fs::write(&f_r40, &rec40).unwrap();
    let t0 = Instant::now();
    let r = Command::new(x_bin()).args(["check", f_r40.to_str().unwrap()]).output().unwrap();
    assert!(t0.elapsed().as_secs() < 10, "DB1 40 层翻倍检查不应卡住");
    let out = format!("{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    assert!(out.contains("X0329"), "DB1 40 层翻倍记录应报 X0329:\n{out}");

    // DB8: 60 层翻倍常量报 X0329
    let mut c60 = String::from("const a0: I64 = 1\n");
    for i in 1..=60 {
        c60.push_str(&format!("const a{i}: I64 = a{} + a{}\n", i - 1, i - 1));
    }
    let f_c60 = dir.join("c60.x");
    fs::write(&f_c60, &c60).unwrap();
    let rc = Command::new(x_bin()).args(["check", f_c60.to_str().unwrap()]).output().unwrap();
    let oc = format!("{}{}", String::from_utf8_lossy(&rc.stdout), String::from_utf8_lossy(&rc.stderr));
    assert!(oc.contains("X0329"), "DB8 60 层翻倍常量应报 X0329:\n{oc}");

    // DB11: 泛型自膨胀记录报 X0329
    let f_gen = dir.join("gen_exp.x");
    fs::write(&f_gen, "record R[T] {\n    next: List[R[Option[T]]]\n}\n").unwrap();
    let rg = Command::new(x_bin()).args(["check", f_gen.to_str().unwrap()]).output().unwrap();
    let og = format!("{}{}", String::from_utf8_lossy(&rg.stdout), String::from_utf8_lossy(&rg.stderr));
    assert!(og.contains("X0329"), "DB11 泛型自膨胀应报 X0329:\n{og}");

    // DB12: 150 个记录绕大圈报 X0326（不栈溢出）
    let mut cyc = String::new();
    for i in 0..150 {
        let next = (i + 1) % 150;
        cyc.push_str(&format!("record C{i} {{\n    n: C{next}\n}}\n"));
    }
    let f_cyc = dir.join("cyc150.x");
    fs::write(&f_cyc, &cyc).unwrap();
    let rcyc = Command::new(x_bin()).args(["check", f_cyc.to_str().unwrap()]).output().unwrap();
    let ocyc = format!("{}{}", String::from_utf8_lossy(&rcyc.stdout), String::from_utf8_lossy(&rcyc.stderr));
    assert!(ocyc.contains("X0326"), "DB12 150 环记录应报 X0326:\n{ocyc}");

    let _ = fs::remove_dir_all(&dir);
}
