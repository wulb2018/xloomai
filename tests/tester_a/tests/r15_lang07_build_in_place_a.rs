//! R15 lang-07 验收测试（tester_a）：
//! 循环中的原地构造、借用保护、独占转交与立即释放（A2–A7, A10, A11），
//! 均使用开发版 xhost（保留释放后填充校验）运行，并用 --memory 16m 确定性验证 A3 内存回收不累积。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bin_path(name: &str) -> PathBuf {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    if let Ok(dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(dir).join("debug").join(format!("{name}{suffix}"));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("{name}{suffix}"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("x_r15_lang07_{tag}_{pid}_{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_x(src: &Path, out: &Path) {
    let res = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build failed for {}:\nstdout={}\nstderr={}",
        src.display(),
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

#[test]
fn r15_lang07_wrap_reclaim_borrows_strings_maps_and_cross_owner() {
    let dir = temp_dir("core");
    let src = dir.join("l07.x");
    fs::write(
        &src,
        r#"record Wrap {
    depth: I64
    kids: List[Wrap]
}

record SharedText {
    label: String
    raw: Bytes
    tags: List[String]
}

record Holder {
    items: List[I64]
}

fn (var h: Holder) take_ext(xs: List[I64]) {
    set h.items = xs
}

fn wrap_depth(n: I64) -> I64 {
    var cur = Wrap { depth: 1, kids: [] }
    for i in 0..n {
        set cur = Wrap { depth: i + 2, kids: [cur] }
    }
    return cur.depth
}

fn borrow_and_alias_checks() -> String {
    // A4: const / if const / match / for 绑定期间整换与改项，原绑定值不受影响
    var src_list: List[I64] = [10, 20]
    const snap = src_list
    set src_list = [99]
    src_list.push(100)
    const a4_const = snap[0] + snap[1]

    var opt_box: Option[List[I64]] = some([3, 4])
    var a4_if = 0
    if const inner = opt_box {
        set opt_box = some([8, 9])
        set a4_if = inner[0] + inner[1]
    }

    var m_src: Option[List[I64]] = some([5, 6])
    const a4_match = match m_src {
        some(v) => v[0] + v[1]
        none => 0
    }
    set m_src = none

    var loop_src: List[List[I64]] = [[1, 2], [3, 4]]
    var a4_for = 0
    for elem in loop_src {
        set loop_src = [[9, 9]]
        set a4_for = a4_for + elem[0] + elem[1]
    }

    // A5: 重复引用同一变量、单分支转交另一分支重建
    var tree = Wrap { depth: 1, kids: [] }
    for i in 0..6 {
        if i % 2 == 0 {
            set tree = Wrap { depth: tree.depth + 1, kids: [tree] }
        } else {
            set tree = Wrap { depth: tree.depth + 2, kids: [Wrap { depth: 1, kids: [] }] }
        }
    }
    const a5_depth = tree.depth

    // A7: 动态字符串与 Bytes 跨多份记录共享，反复覆盖局部记录不破坏共享文本
    var recs: List[SharedText] = []
    for i in 0..80 {
        const s = "dyn-text-\{i}"
        const b = s.bytes()
        var tmp = SharedText { label: s, raw: b, tags: [s, "fix"] }
        recs.push(tmp)
        set tmp = SharedText { label: "overwritten-\{i}", raw: "x".bytes(), tags: [] }
        if tmp.label.len() == 0 {
            return "bad"
        }
    }
    const a7_ok = recs[0].label == "dyn-text-0" and recs[79].label == "dyn-text-79" and recs[79].raw == "dyn-text-79".bytes() and recs[40].tags[0] == "dyn-text-40"

    // A10: get / match / values 期间替换同键、remove 后重插、update 原值返回
    var mp: Map[String, List[I64]] = Map.new()
    set mp["k"] = [1, 2, 3]
    const g0 = mp.get("k").unwrap_or([])
    set mp["k"] = [9]
    mp.remove("k")
    set mp["k"] = [4, 5]
    mp.update(key: "k", start: [], f: |old| old)
    var val_sum = 0
    for _, vs in mp {
        set mp["k"] = [100]
        set val_sum = val_sum + vs[0] + vs[1]
    }
    const a10_ok = g0.len() == 3 and g0[2] == 3 and val_sum == 9 and mp["k"][0] == 100

    return "\{a4_const}:\{a4_if}:\{a4_match}:\{a4_for}|\{a5_depth}|\{a7_ok}|\{a10_ok}"
}

/// lang-07 综合测试线。
strand Demo @1 {
    var bank: List[List[I64]] = [[1, 2, 3], [4, 5, 6], [7, 8, 9]]
    var state_lists: List[List[I64]] = [[8]]

    /// A2: wrap n 层返回深度 n+1（需走独占转交，50000 层不退化）。
    tool wrap(n: I64) -> I64 {
        return wrap_depth(n)
    }

    /// A3: 100 项列表自映射加一循环 rounds 次，在 --memory 16m 下验证立即释放不累积。
    tool map_reclaim(rounds: I64) -> I64 {
        var xs: List[I64] = []
        for i in 0..100 {
            xs.push(i)
        }
        for _ in 0..rounds {
            set xs = xs.map(|v| v + 1)
        }
        return xs[99]
    }

    /// A4/A5/A6/A7/A10 + trial 多次覆盖线字段放弃恢复。
    tool core_and_trial() -> String {
        const core = borrow_and_alias_checks()
        trial {
            for i in 0..8 {
                set state_lists = copy([[i, i + 1]])
                set state_lists[0][0] = i + 10
            }
            require false
        } otherwise {
            const kept = state_lists[0][0]
            return "\{core}|\{kept}"
        }
        return "unreachable"
    }

    /// A11: 跨主人容器（从线字段 pop / remove / 可变方法放入同层局部容器后替换项、整换、跨 wait）。
    tool cross_owner_a11() -> I64 {
        var outer_pool: List[List[I64]] = [[10, 20], [30, 40]]
        var total = 0
        for turn in 0..4 {
            var local_list: List[List[I64]] = []
            if const taken = bank.pop() {
                local_list.push(taken)
            }
            if const taken2 = outer_pool.pop() {
                local_list.push(taken2)
            }
            var h = Holder { items: [1, 2] }
            if local_list.len() > 0 {
                h.take_ext(local_list[0])
            }
            wait 1ms
            // 替换项与整换局部容器（不得因跨主人提前释放而断线）
            if local_list.len() > 0 {
                set total = total + local_list[0][0]
                set local_list[0] = [turn, turn + 1]
            }
            set local_list = [[99]]
            set total = total + h.items[0] + local_list[0][0]
        }
        return total
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    build_x(&src, &out_dir);
    let xs = out_dir.join("l07.Demo.xs");

    // 1) A2: wrap 5000 与 50000 层（50000 层用 --stack 64m 防止 50000 层销毁递归深）
    let r_w5k = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", r#"1.wrap={"n":5000}"#])
        .output()
        .unwrap();
    assert_eq!(r_w5k.status.code(), Some(0), "lang-07 A2 wrap(5000) stderr={}", String::from_utf8_lossy(&r_w5k.stderr));
    assert!(String::from_utf8_lossy(&r_w5k.stdout).contains("= 5001"));

    let r_w50k = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", r#"1.wrap={"n":50000}"#])
        .output()
        .unwrap();
    assert_eq!(r_w50k.status.code(), Some(0), "lang-07 A2 wrap(50000) stderr={}", String::from_utf8_lossy(&r_w50k.stderr));
    assert!(String::from_utf8_lossy(&r_w50k.stdout).contains("= 50001"));

    // 2) A3: 100 项列表自映射 50,000 圈（总分配 > 40 MB），在 --memory 16m 下必须通过（证明立即释放！）
    let r_a3 = Command::new(bin_path("xhost"))
        .args([
            "--memory",
            "16m",
            xs.to_str().unwrap(),
            "--call-json",
            r#"1.map_reclaim={"rounds":50000}"#,
        ])
        .output()
        .unwrap();
    assert_eq!(
        r_a3.status.code(),
        Some(0),
        "lang-07 A3 50,000 圈在 --memory 16m 下应立即释放不超限: stderr={}",
        String::from_utf8_lossy(&r_a3.stderr)
    );
    assert!(
        String::from_utf8_lossy(&r_a3.stdout).contains("= 50099"),
        "lang-07 A3 结果不对: {}",
        String::from_utf8_lossy(&r_a3.stdout)
    );

    // 3) A4/A5/A6/A7/A10
    let r_core = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.core_and_trial={}"])
        .output()
        .unwrap();
    assert_eq!(r_core.status.code(), Some(0), "lang-07 core_and_trial stderr={}", String::from_utf8_lossy(&r_core.stderr));
    let out_core = String::from_utf8_lossy(&r_core.stdout);
    // a4_const=30, a4_if=7, a4_match=11, a4_for=10; a5_depth=1+1+2+1+2+1+2=10; a7=true; a10=true; kept=8
    let want_core = "30:7:11:10|10|true|true|8";
    assert!(out_core.contains(want_core), "lang-07 core_and_trial 输出不符:\ngot:  {out_core}\nwant: {want_core}");

    // 4) A11: 跨主人容器放入局部后换项、整换、跨 wait 不断线
    let r_a11 = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.cross_owner_a11={}"])
        .output()
        .unwrap();
    assert_eq!(
        r_a11.status.code(),
        Some(0),
        "lang-07 A11 跨主人容器换项/整换不应断线: stderr={}",
        String::from_utf8_lossy(&r_a11.stderr)
    );
    // round 0: bank.pop=[7,8,9], total+=7+7+99=113
    // round 1: bank.pop=[4,5,6], total+=4+4+99=107 (220)
    // round 2: bank.pop=[1,2,3], total+=1+1+99=101 (321)
    // round 3: bank empty, outer_pool empty, h.items=[1,2], total+=1+99=100 (421)
    assert!(
        String::from_utf8_lossy(&r_a11.stdout).contains("= 421"),
        "lang-07 A11 返回值不对: {}",
        String::from_utf8_lossy(&r_a11.stdout)
    );

    let _ = fs::remove_dir_all(&dir);
}
