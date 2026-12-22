//! M7 MP1–MP11 测试：Map、List.insert、List.sorted 在小表/大表边界、随机对照、各键值类型、线内使用、JSON 编码与 XIR 0.1。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_m7_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn m7_mp1_to_mp10_map_insert_sorted_via_x_test() {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("m7_pkg");
    fs::write(dir.join("x.pack"), "pack m7_demo @0.1.0\n").unwrap();

    fs::write(
        dir.join("lib.x"),
        r#"/// 区分类型键。
pub distinct KeyId = I64

/// 含字符串字段的记录键。
pub record RecKey {
    tag: String
    num: I64
}

/// 含无数据与带数据分支的选择键。
pub choice ChKey {
    a
    b
    num_a(v: I64)
    num_b(v: I64)
}

/// 跨线传 Map 的接口。
pub interface MapRelay @1 {
    fn roundtrip(m: Map[String, I64]) -> Map[String, I64]
}

/// 接收并修改 Map 的提供方线。
strand Relay @1 {
    /// 对外接口。
    give relay: MapRelay@1
    weave {
        provide relay = self
    }
    fn roundtrip(m: Map[String, I64]) -> Map[String, I64] {
        var out = m
        if out.contains("k9") {
            out.insert(key: "from_relay", value: 999)
        }
        return out
    }
}

/// 在线里使用 Map（var/keep、copy、remove 不用 copy、JSON 编码与跨线传递）。
strand MapHolder @1 {
    need relay: MapRelay@1
    var store: Map[String, I64] = Map.new()
    keep persisted: Map[I64, String] = Map.new()

    /// 写入并读取。
    tool put_and_get(k: String, v: I64) -> I64 {
        store.insert(key: copy(k), value: v)
        const got = store.get(k) else {
            return -1
        }
        return got
    }

    /// remove 的参数不需要 copy。
    tool del(k: String) -> Option[I64] {
        return store.remove(k)
    }

    /// JSON 字符串键 Map 往返。
    tool echo_str_map(m: Map[String, I64]) -> Map[String, I64] {
        return m
    }

    /// JSON 整数键 Map 往返（编码为二元数组的数组）。
    tool echo_int_map(m: Map[I64, String]) -> Map[I64, String] {
        return m
    }

    /// 跨线传递大表（> 8 项）。
    tool relay_big() -> I64 {
        var m: Map[String, I64] = Map.new()
        var i: I64 = 0
        while i < 12 {
            m.insert(key: "k\{i}", value: i * 10)
            set i = i + 1
        }
        const back = relay.roundtrip(m: m)
        const v = back.get("from_relay") else {
            return -1
        }
        return v + back.len()
    }

    /// 越界 List.insert 断线测试。
    tool oob_insert() -> I64 {
        var xs: List[I64] = [1, 2]
        xs.insert(index: 5, item: 9)
        return xs.len()
    }
}
"#,
    )
    .unwrap();

    fs::write(
        dir.join("m7_test.x"),
        r#"use std.testing

test "MP1+MP2 基本操作、顺序与 7/8/9/16/17 边界" {
    var m: Map[String, I64] = Map.new()
    expect m.len() == 0
    expect m.is_empty()
    expect not m.contains("a")
    expect m.get("a") == none
    expect m.remove("a") == none

    // 颠倒参数顺序插入
    m.insert(value: 1, key: "a")
    m.insert(key: "b", value: 2)
    m.insert(key: "c", value: 3)
    // 换值不改变顺序
    m.insert(key: "b", value: 20)
    expect m.keys() == ["a", "b", "c"]
    expect m.values() == [1, 20, 3]

    // 删除中间项后再插入排到末尾
    expect m.remove("b") == some(20)
    expect m.remove("b") == none
    expect m.keys() == ["a", "c"]
    m.insert(key: "b", value: 200)
    expect m.keys() == ["a", "c", "b"]

    // clear 后继续使用，跨越 7/8/9/16/17 边界
    m.clear()
    expect m.is_empty()
    var i: I64 = 0
    while i < 18 {
        m.insert(key: "k\{i}", value: i)
        if i == 6 or i == 7 or i == 8 or i == 15 or i == 16 {
            expect m.len() == i + 1
            expect m.get("k\{i}") == some(i)
            expect m.get("k0") == some(0)
        }
        set i = i + 1
    }
    expect m.remove("k0") == some(0)
    expect m.remove("k8") == some(8)
    expect m.remove("k17") == some(17)
    expect m.len() == 15
    expect m.get("k9") == some(9)
}

test "MP3 随机对照（整数键与字符串键，反复跨越 8 项阈值）" {
    var m_int: Map[I64, I64] = Map.new()
    var ref_keys: List[I64] = []
    var ref_vals: List[I64] = []
    var seed: I64 = 1234567
    var step: I64 = 0
    while step < 600 {
        set seed = ((seed * 1103515245) + 12345) % 2147483647
        const op = seed % 3
        const k = (seed / 3) % 25
        const v = step + 1
        // 在参照列表里找 k
        var idx: I64 = -1
        var j: I64 = 0
        while j < ref_keys.len() {
            if ref_keys[j] == k {
                set idx = j
            }
            set j = j + 1
        }
        if op == 0 or op == 1 {
            m_int.insert(key: k, value: v)
            if idx >= 0 {
                set ref_vals[idx] = v
            } else {
                ref_keys.push(item: k)
                ref_vals.push(item: v)
            }
        } else {
            const got = m_int.remove(k)
            if idx >= 0 {
                expect got == some(ref_vals[idx])
                var nk: List[I64] = []
                var nv: List[I64] = []
                var t: I64 = 0
                while t < ref_keys.len() {
                    if t != idx {
                        nk.push(item: ref_keys[t])
                        nv.push(item: ref_vals[t])
                    }
                    set t = t + 1
                }
                set ref_keys = nk
                set ref_vals = nv
            } else {
                expect got == none
            }
        }
        if step % 100 == 0 {
            expect m_int.keys() == ref_keys
            expect m_int.values() == ref_vals
        }
        set step = step + 1
    }
    expect m_int.keys() == ref_keys
    expect m_int.values() == ref_vals
}

test "MP4+MP5 各类键值类型（含记录/选择/区分类型/汉字/嵌套 Map）" {
    var mb: Map[Bool, Unit] = Map.new()
    mb.insert(key: true, value: ())
    mb.insert(key: false, value: ())
    expect mb.len() == 2

    var mc: Map[Char, String] = Map.new()
    mc.insert(key: '中', value: "zh")
    mc.insert(key: 'A', value: "en")
    expect mc.get('中') == some("zh")

    var mr: Map[RecKey, I64] = Map.new()
    mr.insert(key: RecKey { tag: "你好", num: 1 }, value: 10)
    mr.insert(key: RecKey { tag: "你好", num: 2 }, value: 20)
    expect mr.get(RecKey { tag: "你好", num: 1 }) == some(10)

    var mch: Map[ChKey, I64] = Map.new()
    mch.insert(key: ChKey.a, value: 1)
    mch.insert(key: ChKey.b, value: 2)
    mch.insert(key: ChKey.num_a(v: 7), value: 3)
    mch.insert(key: ChKey.num_b(v: 7), value: 4)
    expect mch.get(ChKey.num_a(v: 7)) == some(3)
    expect mch.get(ChKey.num_b(v: 7)) == some(4)

    var md: Map[KeyId, Option[I64]] = Map.new()
    md.insert(key: KeyId(-5), value: some(5))
    md.insert(key: KeyId(0), value: none)
    expect md.get(KeyId(-5)) == some(some(5))
    expect md.get(KeyId(0)) == some(none)

    // 嵌套 Map
    var inner: Map[I64, String] = Map.new()
    inner.insert(key: 1, value: "one")
    var outer: Map[String, Map[I64, String]] = Map.new()
    outer.insert(key: "first", value: inner)
    const got_in = outer.get("first") else {
        fail("missing inner")
    }
    expect got_in.get(1) == some("one")
}

test "MP6+MP7 值语义互不影响、相等与插值" {
    var a: Map[String, I64] = Map.new()
    a.insert(key: "x", value: 1)
    a.insert(key: "y", value: 2)
    var b = a
    b.insert(key: "z", value: 3)
    expect a.len() == 2 and b.len() == 3

    // 插入顺序不同但内容相同 -> 相等
    var c: Map[String, I64] = Map.new()
    c.insert(key: "y", value: 2)
    c.insert(key: "x", value: 1)
    expect a == c
    expect a != b

    // 插值格式
    const empty_m: Map[String, I64] = Map.new()
    var one_m: Map[String, I64] = Map.new()
    one_m.insert(key: "a", value: 1)
    expect "\{empty_m}" == "{}"
    expect "\{one_m}" == "{\"a\": 1}"

    // 自引用 insert
    var xs: List[I64] = [10, 20, 30]
    xs.insert(index: 0, item: xs[2])
    expect xs == [30, 10, 20, 30]
}

test "MP8 在线里使用 Map、JSON 编码与跨线传递" {
    weave Relay
    const h = weave MapHolder
    expect h.put_and_get(k: "alpha", v: 7) == 7
    expect h.del(k: "alpha") == some(7)
    expect h.del(k: "alpha") == none
    expect h.relay_big() == 999 + 13

    const r1 = testing.call_json(h: h, name: "echo_str_map", args: "{\"m\":{\"a\":1,\"b\":2}}")
    const s1 = match r1 {
        ok(s) => s
        err(_) => ""
    }
    expect s1 == "{\"a\":1,\"b\":2}"

    const r2 = testing.call_json(h: h, name: "echo_int_map", args: "{\"m\":[[1,\"one\"],[2,\"two\"]]}")
    const s2 = match r2 {
        ok(s) => s
        err(_) => ""
    }
    expect s2 == "[[1,\"one\"],[2,\"two\"]]"
}

test "MP9+MP10 List.insert 与 List.sorted" {
    var xs: List[String] = []
    xs.insert(index: 0, item: "b")
    xs.insert(index: 0, item: "a")
    xs.insert(index: 2, item: "d")
    xs.insert(index: 2, item: "c")
    expect xs == ["a", "b", "c", "d"]

    const empty_l: List[I64] = []
    expect empty_l.sorted() == []
    const orig: List[I64] = [5, 1, 4, 1, 3, 2]
    const s = orig.sorted()
    expect s == [1, 1, 2, 3, 4, 5]
    expect orig == [5, 1, 4, 1, 3, 2]

    const strs: List[String] = ["c", "a", "b"]
    expect strs.sorted() == ["a", "b", "c"]
    const flts: List[F64] = [3.5, -1.0, 0.5]
    expect flts.sorted() == [-1.0, 0.5, 3.5]
    const durs: List[Duration] = [2s, 500ms, 1s]
    expect durs.sorted() == [500ms, 1s, 2s]
}
"#,
    )
    .unwrap();

    let out = Command::new(&x).args(["test"]).arg(&dir).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "M7 x test 失败:\nstdout={stdout}\nstderr={stderr}"
    );

    // MP11: --xir 0.1 降级、xir 校验、build 与 xhost 调用
    let out01 = dir.join("out_01");
    let low01 = Command::new(&x)
        .args(["lower", "--xir", "0.1"])
        .arg(&dir)
        .args(["--out"])
        .arg(&out01)
        .output()
        .unwrap();
    assert_eq!(low01.status.code(), Some(0), "MP11 lower 0.1 失败:\n{}", String::from_utf8_lossy(&low01.stderr));
    let chk01 = Command::new(&x).args(["xir"]).arg(&out01).output().unwrap();
    assert_eq!(chk01.status.code(), Some(0), "MP11 x xir 0.1 失败:\n{}", String::from_utf8_lossy(&chk01.stderr));

    let b01 = dir.join("build_01");
    let build01 = Command::new(&x)
        .args(["build", "--xir", "0.1"])
        .arg(&dir)
        .args(["--out"])
        .arg(&b01)
        .output()
        .unwrap();
    assert_eq!(build01.status.code(), Some(0), "MP11 build 0.1 失败:\n{}", String::from_utf8_lossy(&build01.stderr));

    let xhost = bin_path("xhost");
    let run01 = Command::new(&xhost)
        .arg(b01.join("m7_demo.Relay.xs"))
        .arg(b01.join("m7_demo.MapHolder.xs"))
        .args(["--call-json", "2.relay_big={}"])
        .output()
        .unwrap();
    let run_out = String::from_utf8_lossy(&run01.stdout);
    assert_eq!(run01.status.code(), Some(0), "MP11 xhost 0.1 运行失败:\n{run_out}\n{}", String::from_utf8_lossy(&run01.stderr));
    assert!(run_out.contains("1012"), "MP11 应返回 999+13=1012:\n{run_out}");

    let _ = fs::remove_dir_all(&dir);
}
