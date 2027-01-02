//! test-02 第 1 块：F2 值互不影响、少复制（VA1–VA10）与小块内存边界/稳定（MR2–MR5）。
//!
//! 依据：`tests/scope/F2-values-claude.md`、`tests/scope/F2-memory-linux.md`、`spec/types.md` 7.2。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::Value;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_f2_{tag}_{}_{n}",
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

fn assert_x_test_all_pass(pkg: &Path, expected_cases: usize) {
    let out = Command::new(x_bin())
        .args(["test", "--json", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "x test {:?} 应全部通过:\nstdout={stdout}\nstderr={stderr}",
        pkg
    );
    let mut passed = 0usize;
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if v.get("test").is_some() {
                assert_eq!(v["status"], "pass", "测试失败: {v}\nstderr={stderr}");
                passed += 1;
            }
        }
    }
    assert_eq!(
        passed, expected_cases,
        "预期运行 {expected_cases} 个测试，实际 {passed}:\nstdout={stdout}"
    );
}

fn build_x(src_dir: &Path, out_dir: &Path) {
    let out = Command::new(x_bin())
        .args([
            "build",
            src_dir.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src_dir,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

// ============================================================================
// VA1–VA4: 参数隔离、跨线等待与 together for、求值次序、修改接收者
// ============================================================================

#[test]
fn f2_va1_va2_va3_va4_params_wait_order_and_mut_receiver() {
    let dir = temp_dir("va1_4");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack f2va14 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 嵌套记录。
pub record Boxed {
    name: String
    items: List[I64]
}

/// 测试求值次序用的双字段记录。
pub record TwoLists {
    first: List[I64]
    second: List[I64]
}

/// 可修改接收者的桶。
pub record Bucket {
    label: String
    nums: List[I64]
}

fn (var b: Bucket) pour(other: Bucket) {
    for n in other.nums {
        b.nums.push(n)
    }
}

fn mutate_local_copies(
    xs: List[I64],
    mp: Map[String, I64],
    txt: String,
    bx: Boxed,
) -> Bool {
    var lxs = xs
    lxs.push(999)
    var lmp = mp
    lmp.insert(key: "extra", value: 99)
    var ltxt = "\{txt}-tail"
    var lbx = bx
    lbx.items.push(888)
    return (lxs.len() == xs.len() + 1
        and lmp.len() == mp.len() + 1
        and ltxt != txt
        and lbx.items.len() == bx.items.len() + 1)
}

/// 跨线等待接口。
pub interface HoldWait @1 {
    /// 等待一段时间后返回参数快照。
    fn hold_snapshot(xs: List[I64], mp: Map[String, I64], bx: Boxed) -> String
    /// 等待一段时间后返回单个元素文本。
    fn hold_item(x: I64) -> String
}

/// 等待并校验参数不被调用方修改的线。
strand Waiter @1 {
    /// 提供等待接口。
    give waiter: HoldWait@1

    weave {
        provide waiter = self
    }

    /// 等待 40ms 后返回收到的参数摘要。
    fn hold_snapshot(xs: List[I64], mp: Map[String, I64], bx: Boxed) -> String {
        wait 40ms
        const v = mp.get("k").unwrap_or(-1)
        return "\{xs.len()}:\{xs[0]}:\{v}:\{bx.name}:\{bx.items.len()}"
    }

    /// 等待 40ms 后返回元素文本。
    fn hold_item(x: I64) -> String {
        wait 40ms
        return "v\{x}"
    }
}

/// VA1–VA4 测试主线。
strand Vault @1 {
    need waiter: HoldWait@1

    var xs: List[I64] = [1, 2]
    var mp: Map[String, I64] = Map.new()
    var txt: String = "orig"
    var bx: Boxed = Boxed { name: "box0", items: [10, 20] }

    var rows: List[List[I64]] = [[10], [20]]
    var map_rows: List[Map[String, I64]] = []
    var buckets: List[Bucket] = []
    var order_log: List[String] = []

    fn mutate_fields_deep() {
        xs.push(77)
        mp.insert(key: copy("k"), value: 999)
        set txt = copy("changed")
        var new_items = bx.items
        new_items.push(30)
        set bx = copy(Boxed { name: "box1", items: new_items })
    }

    fn mutate_fields_layer1() {
        xs.push(66)
        mutate_fields_deep()
    }

    fn check_params_after_field_mutation(
        p_xs: List[I64],
        p_mp: Map[String, I64],
        p_txt: String,
        p_bx: Boxed,
    ) -> Bool {
        // 直接改 + 隔层函数改字段
        xs.push(55)
        mutate_fields_layer1()
        // 参数仍保持调用时的值
        const p_mp_val = p_mp.get("k").unwrap_or(-1)
        return (p_xs == [1, 2]
            and p_mp_val == 7
            and p_txt == "orig"
            and p_bx.name == "box0"
            and p_bx.items == [10, 20])
    }

    /// VA1：把字段和局部 var 传给函数，直接/隔层修改后参数与原值不受影响。
    tool test_va1() -> Bool {
        set xs = copy([1, 2])
        var m0: Map[String, I64] = Map.new()
        m0.insert(key: "k", value: 7)
        set mp = copy(m0)
        set txt = copy("orig")
        set bx = copy(Boxed { name: "box0", items: [10, 20] })

        const field_ok = check_params_after_field_mutation(
            p_xs: xs,
            p_mp: mp,
            p_txt: txt,
            p_bx: bx,
        )
        const mutated_ok = (xs == [1, 2, 55, 66, 77]
            and mp.get("k") == some(999)
            and txt == "changed"
            and bx.name == "box1"
            and bx.items == [10, 20, 30])

        var l_xs: List[I64] = [3, 4]
        var l_mp: Map[String, I64] = Map.new()
        l_mp.insert(key: "a", value: 1)
        var l_txt = "hello"
        var l_bx = Boxed { name: "local", items: [5, 6] }
        const local_ok = mutate_local_copies(xs: l_xs, mp: l_mp, txt: l_txt, bx: l_bx)
        const local_preserved = (l_xs == [3, 4]
            and l_mp.len() == 1
            and l_txt == "hello"
            and l_bx.items == [5, 6])

        return field_ok and mutated_ok and local_ok and local_preserved
    }

    /// VA2 准备初始字段。
    tool va2_reset() {
        set xs = copy([10, 20, 30])
        var m0: Map[String, I64] = Map.new()
        m0.insert(key: "k", value: 42)
        set mp = copy(m0)
        set bx = copy(Boxed { name: "init", items: [1, 2] })
    }

    /// VA2a：把字段传给别的线并等待。
    tool va2_call_waiter() -> String {
        return waiter.hold_snapshot(xs: xs, mp: mp, bx: bx)
    }

    /// VA2b：together for 遍历字段并等待。
    tool va2_together_for() -> List[String] {
        return together for x in xs limit 3 {
            waiter.hold_item(x)
        }
    }

    /// VA2 并发修改者：等 10ms 后在对方等待期间改掉所有字段。
    tool va2_mutate_during_wait() -> Bool {
        wait 10ms
        set xs = copy([999])
        var m1: Map[String, I64] = Map.new()
        m1.insert(key: "k", value: -999)
        set mp = copy(m1)
        set bx = copy(Boxed { name: "mutated", items: [9, 9, 9, 9] })
        return true
    }

    fn mutate_xs_ret(v: I64) -> List[I64] {
        xs.push(v)
        return xs
    }

    fn pair_label(a: List[I64], b: List[I64]) -> String {
        return "\{a.len()}:\{b.len()}"
    }

    fn bump_and_val(x: I64) -> I64 {
        xs.push(x + 100)
        return x * 10
    }

    /// VA3：参数按声明次序、记录按声明次序、== 左到右、xs.map 先求接收者。
    tool test_va3() -> Bool {
        // 写的次序与声明一致
        set xs = copy([1, 2])
        const r1 = pair_label(a: xs, b: mutate_xs_ret(9))
        // 写的次序颠倒，但仍按声明次序先求 a 再求 b
        set xs = copy([1, 2])
        const r2 = pair_label(b: mutate_xs_ret(9), a: xs)
        if r1 != "2:3" or r2 != "2:3" {
            return false
        }

        // 记录字面量按声明次序求字段
        set xs = copy([1, 2])
        const rec_rev = TwoLists { second: mutate_xs_ret(8), first: xs }
        if rec_rev.first != [1, 2] or rec_rev.second != [1, 2, 8] {
            return false
        }

        // xs == 改了 xs 的调用：从左到右，左边是 [1, 2]，右边是 [1, 2, 7]
        set xs = copy([1, 2])
        const eq_lr = xs == mutate_xs_ret(7)
        // 反过来先改再读右边，两边都是 [1, 2, 7]
        set xs = copy([1, 2])
        const eq_rl = mutate_xs_ret(7) == xs
        if eq_lr or not eq_rl {
            return false
        }

        // xs.map(|x| 改了 xs 的调用)：先求接收者 [1, 2]，map 只处理 2 项
        set xs = copy([1, 2])
        const mapped = xs.map(|x| bump_and_val(x))
        return mapped == [10, 20] and xs == [1, 2, 101, 102]
    }

    fn pick_row_idx() -> I64 {
        order_log.push(copy("i"))
        return 0
    }

    fn grow_rows_and_val() -> I64 {
        order_log.push(copy("j"))
        for k in 0..64 {
            rows.push(copy([100 + k]))
        }
        return 77
    }

    fn pick_map_idx() -> I64 {
        order_log.push(copy("mi"))
        return 0
    }

    fn grow_map_rows_and_val() -> I64 {
        order_log.push(copy("mj"))
        for k in 0..40 {
            var extra: Map[String, I64] = Map.new()
            extra.insert(key: "x", value: k)
            map_rows.push(copy(extra))
        }
        return 555
    }

    fn pick_bucket_idx() -> I64 {
        order_log.push(copy("bi"))
        return 0
    }

    fn grow_buckets_and_other() -> Bucket {
        order_log.push(copy("bj"))
        for k in 0..40 {
            buckets.push(copy(Bucket { label: "b\{k}", nums: [k] }))
        }
        return Bucket { label: "src", nums: [88, 99] }
    }

    /// VA4：修改接收者先求下标再求参数、扩容后仍改中原来的行、映射、var 接收者与 b.pour(b)。
    tool test_va4() -> Bool {
        set order_log = copy([])
        set rows = copy([[10], [20]])
        rows[pick_row_idx()].push(grow_rows_and_val())
        if order_log != ["i", "j"] or rows[0] != [10, 77] or rows.len() != 66 {
            return false
        }

        // 映射接收者：列表里的 Map 在参数扩容列表后仍插入第 0 个 Map
        set order_log = copy([])
        var first_m: Map[String, I64] = Map.new()
        first_m.insert(key: "init", value: 1)
        set map_rows = copy([first_m])
        map_rows[pick_map_idx()].insert(key: copy("added"), value: grow_map_rows_and_val())
        if (order_log != ["mi", "mj"]
            or map_rows[0].get("added") != some(555)
            or map_rows[0].get("init") != some(1)
            or map_rows.len() != 41) {
            return false
        }

        // (var p: T) 方法：参数扩容 buckets 后仍改中 buckets[0]
        set order_log = copy([])
        set buckets = copy([Bucket { label: "main", nums: [1, 2] }])
        buckets[pick_bucket_idx()].pour(copy(grow_buckets_and_other()))
        if (order_log != ["bi", "bj"]
            or buckets[0].nums != [1, 2, 88, 99]
            or buckets.len() != 41) {
            return false
        }

        // b.pour(b)：接收者和参数是同一个，能结束且读到原来的内容
        var b = Bucket { label: "self", nums: [1, 2, 3] }
        b.pour(b)
        return b.nums == [1, 2, 3, 1, 2, 3]
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("va1_4_test.x"),
        r#"test "VA1 参数隔离（字段与 var，直接/隔层修改）" {
    weave Waiter
    const v = weave Vault
    expect v.test_va1()
}

test "VA2 跨线等待与 together for 在字段被并发修改时拿到调用时的值" {
    weave Waiter
    const v = weave Vault
    v.va2_reset()
    const r1 = together {
        snap: v.va2_call_waiter()
        mut_ok: v.va2_mutate_during_wait()
    }
    expect r1.mut_ok
    expect r1.snap == "3:10:42:init:2"

    v.va2_reset()
    const r2 = together {
        items: v.va2_together_for()
        mut_ok: v.va2_mutate_during_wait()
    }
    expect r2.mut_ok
    expect r2.items == ["v10", "v20", "v30"]
}

test "VA3 求值次序（声明顺序、== 左到右、map 先求接收者）" {
    weave Waiter
    const v = weave Vault
    expect v.test_va3()
}

test "VA4 修改接收者（下标先求、扩容后仍改中、Map、var 接收者与自 pour）" {
    weave Waiter
    const v = weave Vault
    expect v.test_va4()
}
"#,
    )
    .unwrap();

    assert_x_test_all_pass(&pkg, 4);
    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// VA5–VA7: for 快照、各类取出结果独立、各种函数返回值独立
// ============================================================================

#[test]
fn f2_va5_va6_va7_for_extractors_and_returns() {
    let dir = temp_dir("va5_7");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack f2va57 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 包装记录。
pub record WrapList {
    data: List[I64]
}

fn (w: WrapList) choose_data(use_self: Bool, fallback: List[I64]) -> List[I64] {
    if use_self {
        return w.data
    }
    return fallback
}

fn pick_generic[T](flag: Bool, a: T, b: T) -> T {
    if flag {
        return a
    }
    return b
}

fn rec_pick(n: I64, seed: List[I64]) -> List[I64] {
    if n <= 0 {
        return seed
    }
    if n == 1 {
        return [100, 200]
    }
    return rec_pick(n: n - 2, seed: seed)
}

fn mutual_a(n: I64, seed: List[I64]) -> List[I64] {
    if n <= 0 {
        return seed
    }
    return mutual_b(n: n - 1, seed: seed)
}

fn mutual_b(n: I64, seed: List[I64]) -> List[I64] {
    if n <= 0 {
        return [7, 8]
    }
    return mutual_a(n: n - 1, seed: seed)
}

fn wait_return(flag: Bool, seed: List[I64]) -> List[I64] {
    wait 2ms
    if flag {
        return seed
    }
    return [42]
}

fn via_result_qmark(mode: I64, seed: List[I64]) -> Result[List[I64], String] {
    const inner: Result[List[I64], String] = match mode {
        0 => ok([1, 2])
        1 => ok(seed)
        _ => err("fail")
    }
    const val = inner?
    return ok(val)
}

/// VA5 与 VA7 线测试。
strand LoopAndRet @1 {
    var field_xs: List[I64] = [10, 20, 30]
    var act_log: List[I64] = [5, 6]

    act append_log(v: I64) {
        forward {
            act_log.push(v)
        }
        backward {
            const popped = act_log.pop()
            if popped.is_none() {
                set act_log = copy(act_log)
            }
        }
    }

    /// VA5：字段遍历期间自己修改且等待，外部也可同时替换字段。
    tool va5_for_field_with_wait() -> List[I64] {
        var seen: List[I64] = []
        for x in field_xs {
            seen.push(x)
            field_xs.push(999)
            wait 10ms
            if x == 20 {
                set field_xs = copy([])
            }
        }
        return seen
    }

    /// VA5 外部并发替换字段。
    tool va5_replace_field() -> Bool {
        wait 5ms
        set field_xs = copy([777, 888])
        return true
    }

    /// VA5 重置字段。
    tool va5_reset() {
        set field_xs = copy([10, 20, 30])
    }

    fn ret_mixed(mode: I64, param: List[I64]) -> List[I64] {
        const picked = match mode {
            0 => [1, 2]
            1 => param
            _ => field_xs
        }
        return picked
    }

    fn ret_wrapped(mode: I64, param: List[I64]) -> WrapList {
        return WrapList { data: ret_mixed(mode: mode, param: param) }
    }

    /// VA7：覆盖新值/参数/字段，经 const/?/match/ok/记录/递归/互递归/泛型/方法/act/wait 返回。
    tool test_va7() -> Bool {
        set field_xs = copy([10, 20, 30])
        var param: List[I64] = [3, 4]

        // 1. 直接 + const + match 返回新值/参数/字段
        var r0 = ret_mixed(mode: 0, param: param)
        var r1a = ret_mixed(mode: 1, param: param)
        var r1b = ret_mixed(mode: 1, param: param)
        var r2a = ret_mixed(mode: 2, param: param)
        var r2b = ret_mixed(mode: 2, param: param)
        r0.push(99)
        r1a.push(99)
        r2a.push(99)
        if param != [3, 4] or r1b != [3, 4] or field_xs != [10, 20, 30] or r2b != [10, 20, 30] {
            return false
        }

        // 2. 经 ? 和 ok(...)
        var rq = via_result_qmark(mode: 1, seed: param).unwrap_or([])
        rq.push(88)
        if param != [3, 4] {
            return false
        }

        // 3. 经记录字面量再返回
        var rw = ret_wrapped(mode: 2, param: param)
        rw.data.push(77)
        if field_xs != [10, 20, 30] {
            return false
        }

        // 4. 递归与互相递归
        var rr = rec_pick(n: 4, seed: param)
        rr.push(11)
        var rm = mutual_a(n: 2, seed: param)
        rm.push(12)
        if param != [3, 4] {
            return false
        }

        // 5. 泛型函数与方法
        var rg = pick_generic(flag: true, a: field_xs, b: param)
        rg.push(13)
        const holder = WrapList { data: field_xs }
        var rmeth = holder.choose_data(use_self: true, fallback: param)
        rmeth.push(14)
        var rmeth2 = holder.choose_data(use_self: false, fallback: param)
        rmeth2.push(15)
        if field_xs != [10, 20, 30] or param != [3, 4] or holder.data != [10, 20, 30] {
            return false
        }

        // 6. act 之后读取字段并改返回副本
        do append_log(9)
        var log_snap = act_log
        log_snap.push(100)
        if act_log != [5, 6, 9] {
            return false
        }

        // 7. 会等待的函数
        var rwait = wait_return(flag: true, seed: field_xs)
        rwait.push(16)
        return field_xs == [10, 20, 30]
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("va5_7_test.x"),
        r#"test "VA5 for 遍历期间增删清空替换（局部 var 与带 wait 的线字段）" {
    // 局部 var：push、pop、clear、整体替换
    var xs: List[I64] = [1, 2, 3, 4]
    var seen_push: List[I64] = []
    for x in xs {
        seen_push.push(x)
        xs.push(x + 100)
    }
    expect seen_push == [1, 2, 3, 4]

    var ys: List[I64] = [10, 20, 30]
    var seen_clear: List[I64] = []
    for y in ys {
        seen_clear.push(y)
        ys.clear()
    }
    expect seen_clear == [10, 20, 30]
    expect ys.is_empty()

    var zs: List[I64] = [7, 8, 9]
    var seen_pop: List[I64] = []
    for z in zs {
        seen_pop.push(z)
        const popped = zs.pop()
        expect popped.is_some()
        set zs = [999]
    }
    expect seen_pop == [7, 8, 9]
    expect zs == [999]

    // 线字段 + wait + 并发替换
    const h = weave LoopAndRet
    h.va5_reset()
    const res = together {
        seen: h.va5_for_field_with_wait()
        replaced: h.va5_replace_field()
    }
    expect res.replaced
    expect res.seen == [10, 20, 30]
}

test "VA6 match/unwrap_or/first/last/get/find/min_by/max_by 双向独立" {
    var nested: List[List[I64]] = [[30, 1], [10, 2, 3], [20]]

    // match
    var opt_list: Option[List[I64]] = some(nested[0])
    var from_match = match opt_list {
        some(v) => v
        none => []
    }
    from_match.push(999)
    expect nested[0] == [30, 1]
    nested[0].push(888)
    expect from_match == [30, 1, 999]
    expect opt_list == some([30, 1])

    // 重置 nested
    set nested = [[30, 1], [10, 2, 3], [20]]

    // unwrap_or（some 路径与 fallback 路径）
    var fallback: List[I64] = [5, 6]
    var u1 = nested.first().unwrap_or(fallback)
    u1.push(111)
    expect nested[0] == [30, 1]
    nested[0].push(222)
    expect u1 == [30, 1, 111]

    const empty_opt: Option[List[I64]] = none
    var u2 = empty_opt.unwrap_or(fallback)
    u2.push(333)
    expect fallback == [5, 6]
    fallback.push(444)
    expect u2 == [5, 6, 333]

    // 重置 nested
    set nested = [[30, 1], [10, 2, 3], [20]]

    // first / last / get
    var f = nested.first().unwrap_or([])
    var l = nested.last().unwrap_or([])
    var g = nested.get(1).unwrap_or([])
    f.push(1)
    l.push(2)
    g.push(3)
    expect nested == [[30, 1], [10, 2, 3], [20]]
    nested[0].push(9)
    nested[1].push(9)
    nested[2].push(9)
    expect f == [30, 1, 1]
    expect l == [20, 2]
    expect g == [10, 2, 3, 3]

    // find / min_by / max_by
    set nested = [[30, 1], [10, 2, 3], [20]]
    var found = nested.find(|xs| xs.len() == 3).unwrap_or([])
    var mn = nested.min_by(|xs| xs[0]).unwrap_or([])
    var mx = nested.max_by(|xs| xs[0]).unwrap_or([])
    found.push(71)
    mn.push(72)
    mx.push(73)
    expect nested == [[30, 1], [10, 2, 3], [20]]
    nested[0].push(81)
    nested[1].push(82)
    expect found == [10, 2, 3, 71]
    expect mn == [10, 2, 3, 72]
    expect mx == [30, 1, 73]
}

test "VA7 函数各种返回路径的值独立性" {
    const h = weave LoopAndRet
    expect h.test_va7()
}
"#,
    )
    .unwrap();

    assert_x_test_all_pass(&pkg, 3);
    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// VA8–VA10 + MR2–MR5: 单次 const 移动限制、循环逃逸与内存稳定、chars 遍历、边界大小
// ============================================================================

#[test]
fn f2_va8_va9_va10_and_mr2_to_mr5() {
    let dir = temp_dir("va8_10");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack f2va810 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 逃出循环的记录。
pub record Entry {
    tag: String
    nums: List[I64]
}

fn push_copy(xs: List[I64], v: I64) -> List[I64] {
    var local = xs
    local.push(v)
    return local
}

fn wait_push_copy(xs: List[I64], v: I64) -> List[I64] {
    wait 2ms
    var local = xs
    local.push(v)
    return local
}

fn repeat_char(ch: String, count: I64) -> String {
    var out = ""
    var chunk = ch
    var rem = count
    while rem > 0 {
        if rem % 2 == 1 {
            set out = "\{out}\{chunk}"
        }
        set rem = rem / 2
        if rem > 0 {
            set chunk = "\{chunk}\{chunk}"
        }
    }
    return out
}

fn loop_escape_build(n: I64) -> List[Entry] {
    var kept: List[Entry] = []
    for i in 0..n {
        // 每轮制造不同大小的临时文字和列表，验证 0xDD 毒化不会破坏逃出循环的值
        const pad = repeat_char(ch: "a", count: (i % 5) * 300)
        const s = "item-\{i}-\{pad.len()}"
        const nums = [i, i * 2, i * 3]
        if i % 10 == 0 {
            kept.push(Entry { tag: s, nums: nums })
        }
    }
    return kept
}

fn loop_return_last(n: I64) -> Entry {
    var last = Entry { tag: "empty", nums: [] }
    for i in 0..n {
        const s = "last-\{i}-payload"
        const nums = [i, i + 1]
        set last = Entry { tag: s, nums: nums }
    }
    return last
}

fn chars_direct_vs_list(init: String, stop_at: I64, skip_idx: I64) -> Bool {
    // 1. 直接 for c in s.chars()（带 break、continue、循环中改 s）
    var s1 = init
    var out1: List[Char] = []
    var idx1: I64 = 0
    for c in s1.chars() {
        const cur = idx1
        set idx1 = idx1 + 1
        set s1 = "OVERWRITTEN"
        if cur == skip_idx {
            continue
        }
        out1.push(c)
        if cur == stop_at {
            break
        }
    }

    // 2. 先写成 const cs = s.chars() 再遍历
    var s2 = init
    const cs = s2.chars()
    var out2: List[Char] = []
    var idx2: I64 = 0
    for c in cs {
        const cur = idx2
        set idx2 = idx2 + 1
        set s2 = "OVERWRITTEN"
        if cur == skip_idx {
            continue
        }
        out2.push(c)
        if cur == stop_at {
            break
        }
    }

    return out1 == out2 and init.chars().len() == cs.len()
}

fn make_small_burst(seed: I64) -> String {
    wait 1ms
    var parts: List[String] = []
    for i in 0..60 {
        parts.push("s\{seed}-\{i}")
    }
    return "\{parts.len()}:\{parts[0]}:\{parts[59]}"
}

/// VA8 undo 与 VA9/MR4 长循环内存稳定性线。
strand ArenaBench @1 {
    var fwd_seen: List[List[I64]] = []
    var undo_seen: List[List[I64]] = []
    var last_summary: String = ""

    fn record_fwd(xs: List[I64]) {
        var tmp = xs
        tmp.push(999)
        fwd_seen.push(copy(xs))
    }

    fn record_undo(xs: List[I64]) {
        var tmp = xs
        tmp.push(888)
        undo_seen.push(copy(xs))
    }

    /// VA8：const 在用两次、循环、lambda、undo、together 里仍各自一份。
    tool test_va8() -> String {
        // 用两次
        const once2 = [1, 2]
        var a = once2
        var b = once2
        a.push(3)
        if b != [1, 2] {
            return "fail:twice"
        }

        // 用在循环里
        const base_loop = [10, 20]
        var loop_res: List[List[I64]] = []
        for i in 0..4 {
            var v = base_loop
            v.push(i)
            loop_res.push(v)
        }
        if loop_res != [[10, 20, 0], [10, 20, 1], [10, 20, 2], [10, 20, 3]] {
            return "fail:loop"
        }

        // 用在 lambda 里
        const base_lam = [5, 6]
        const lam_res = [1, 2, 3].map(|k| push_copy(xs: base_lam, v: k))
        if lam_res != [[5, 6, 1], [5, 6, 2], [5, 6, 3]] {
            return "fail:lambda"
        }

        // 用在 undo 里：base_undo 在 trial 体内被拷出修改后，undo 拿到的仍必须是原始 [7, 8]
        set fwd_seen = copy([])
        set undo_seen = copy([])
        const base_undo = [7, 8]
        trial {
            do record_fwd(base_undo) undo record_undo(base_undo)
            var mod_u = base_undo
            mod_u.push(555)
            require false
        } otherwise {
            set last_summary = copy("undone")
        }
        if undo_seen != [[7, 8]] {
            return "fail:undo:\{undo_seen.len()}"
        }

        // 用在 together 里
        const base_tog = [9, 10]
        const tog = together {
            left: wait_push_copy(xs: base_tog, v: 1)
            right: wait_push_copy(xs: base_tog, v: 2)
        }
        if tog.left != [9, 10, 1] or tog.right != [9, 10, 2] {
            return "fail:together"
        }
        return "ok"
    }

    /// VA10：循环里带等待的 for c in s.chars()。
    tool test_va10_wait() -> Bool {
        var s = "Aé中🚀"
        var out: List[Char] = []
        for c in s.chars() {
            wait 1ms
            set s = "mutated"
            out.push(c)
        }
        const expected = "Aé中🚀".chars()
        return out == expected and expected.len() == 4
    }

    /// VA9 / MR4：一次调用内跑大量大小交替的临时值循环，保留摘要供内存检查。
    tool run_varied_loop(rounds: I64) -> String {
        var total_len: I64 = 0
        var last_tag = ""
        for i in 0..rounds {
            // 交替造几十字节、约 1024 字节、数 KB 临时值
            const sz = match i % 3 {
                0 => 40
                1 => 1024
                _ => 4096
            }
            const s = repeat_char(ch: "z", count: sz)
            set total_len = total_len + s.len()
            if i == rounds - 1 {
                set last_tag = "ok-\{i}-\{s.len()}"
            }
        }
        set last_summary = copy("\{total_len}:\{last_tag}")
        return last_summary
    }

    /// MR5：together 多个分支同时造大量小块并反复合并。
    tool test_mr5_together_burst() -> Bool {
        for iter in 0..20 {
            const res = together for k in [0, 1, 2, 3] limit 4 {
                make_small_burst((iter * 10) + k)
            }
            const first_id = iter * 10
            if res.len() != 4 or res[0] != "60:s\{first_id}-0:s\{first_id}-59" {
                return false
            }
        }
        return true
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("va8_10_test.x"),
        r#"test "VA8 const 单次移动边界（两次、循环、lambda、undo、together）" {
    const h = weave ArenaBench
    expect h.test_va8() == "ok"
}

test "VA9 循环里构造的值放进外部列表和返回后内容完整" {
    const kept = loop_escape_build(100)
    expect kept.len() == 10
    expect kept[0].tag == "item-0-0"
    expect kept[0].nums == [0, 0, 0]
    expect kept[5].tag == "item-50-0"
    expect kept[5].nums == [50, 100, 150]
    expect kept[9].tag == "item-90-0"
    expect kept[9].nums == [90, 180, 270]

    const last = loop_return_last(200)
    expect last.tag == "last-199-payload"
    expect last.nums == [199, 200]
}

test "VA10 s.chars() 1-4字节/空串/break/continue/嵌套/改s/等待" {
    expect chars_direct_vs_list(init: "", stop_at: 99, skip_idx: -1)
    expect chars_direct_vs_list(init: "Aé中🚀B", stop_at: 99, skip_idx: -1)
    expect chars_direct_vs_list(init: "Aé中🚀B", stop_at: 3, skip_idx: 1)

    // 嵌套遍历与 const cs 对比
    const sample = "aé中🚀"
    var pairs1: List[String] = []
    for c1 in sample.chars() {
        for c2 in sample.chars() {
            pairs1.push("\{c1}\{c2}")
        }
    }
    const cs = sample.chars()
    var pairs2: List[String] = []
    for c1 in cs {
        for c2 in cs {
            pairs2.push("\{c1}\{c2}")
        }
    }
    expect pairs1 == pairs2
    expect pairs1.len() == 16

    const h = weave ArenaBench
    expect h.test_va10_wait()
}

test "MR2 大小分界 1023/1024/1025 字节拼接、入列、带出循环与返回" {
    var escaped: List[String] = []
    for sz in [1023, 1024, 1025] {
        const s = repeat_char(ch: "x", count: sz)
        expect s.len() == sz
        escaped.push(s)
    }
    expect escaped[0].len() == 1023
    expect escaped[1].len() == 1024
    expect escaped[2].len() == 1025
    expect escaped[0].starts_with("xxxx") and escaped[2].ends_with("xxxx")
}

test "MR3 多个列表和映射交替增长内容全对" {
    var l1: List[I64] = []
    var l2: List[String] = []
    var m1: Map[String, I64] = Map.new()
    var m2: Map[I64, String] = Map.new()
    for i in 0..3000 {
        l1.push(i)
        l2.push("s\{i}")
        m1.insert(key: "k\{i}", value: i * 3)
        m2.insert(key: i, value: "v\{i}")
    }
    expect l1.len() == 3000 and l2.len() == 3000
    expect m1.len() == 3000 and m2.len() == 3000
    expect l1[0] == 0 and l1[1500] == 1500 and l1[2999] == 2999
    expect l2[0] == "s0" and l2[2999] == "s2999"
    expect m1.get("k0") == some(0) and m1.get("k2999") == some(8997)
    expect m2.get(0) == some("v0") and m2.get(2999) == some("v2999")
}

test "MR5 together 多分支同时造小块并反复合并" {
    const h = weave ArenaBench
    expect h.test_mr5_together_burst()
}
"#,
    )
    .unwrap();

    assert_x_test_all_pass(&pkg, 6);

    // VA9 / MR4 内存不涨校验：经 Runtime 反复执行 run_varied_loop，核对 live_region_bytes 不随次数线性增长
    let out_dir = dir.join("out");
    build_x(&pkg, &out_dir);
    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out_dir.join("f2va810.ArenaBench.xs")).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    let tools = Tools::bind(&rt, id).unwrap();
    let mut after_warmup = 0usize;
    for i in 0..40 {
        let resp = tools
            .call("run_varied_loop", r#"{"rounds":300}"#, Some(Duration::from_secs(10)))
            .unwrap();
        let val = match resp {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("unexpected draft"),
        };
        assert_eq!(
            val,
            Value::from("516000:ok-299-4096"),
            "第 {i} 轮返回值应准确"
        );
        if i == 5 {
            after_warmup = rt.live_region_bytes();
        }
    }
    let after_40 = rt.live_region_bytes();
    assert!(
        after_40 <= after_warmup + 64 * 1024,
        "VA9/MR4 长循环后 live_region_bytes 不应随次数涨: warmup={after_warmup}, after_40={after_40}"
    );
    drop(tools);
    rt.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}
