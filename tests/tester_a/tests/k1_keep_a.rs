//! K1 C2 跨平台测试：keep/migrate 降级（0.2 与 0.1）、结构文本（含递归 ^n 与改名不变）、X1103、限制检查与 XIR 校验。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_k1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn k1_c2_lower_keep_migrate_shapes_v02_v01_and_x1103() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("c2_lower");

    // 1. 完整 keep + migrate + 限制 + 递归类型 + distinct + 选择 + Option + Result 错误并集
    let src = dir.join("k1_full.x");
    fs::write(
        &src,
        r#"/// 区分类型。
distinct Score = I64

/// 泛型记录。
record Box[T] {
    v: T
}

/// 递归树。
record Node {
    v: I64
    next: List[Node]
}

/// 选择。
choice Mode {
    idle
    active(n: I32)
}

/// 错误类型 A。
record ErrB {
    code: I32
}

/// 错误类型 B。
record ErrA {
    msg: String
}

/// 完整 keep 线。
strand FullKeep @2 {
    var scratch: I64 = 0
    keep score: Score = Score(1)
    keep bounded: I64 in 1..=100 = 10
    keep tree: Node = Node { v: 1, next: [] }
    keep mode: Mode = Mode.idle
    keep opt: Option[Box[I32]] = none
    keep res: Result[I64, ErrB | ErrA] = ok(1)

    migrate bounded from I32 as old {
        return widen(old)
    }

    weave {
        log("\{scratch},\{score},\{bounded},\{tree.v}")
    }
}
"#,
    )
    .unwrap();

    // 0.2 降级
    let out_v02 = dir.join("out_v02");
    let r2 = Command::new(&x)
        .args(["lower"])
        .arg(&src)
        .args(["--out"])
        .arg(&out_v02)
        .output()
        .unwrap();
    assert_eq!(
        r2.status.code(),
        Some(0),
        "0.2 lower 失败:\n{}\n{}",
        String::from_utf8_lossy(&r2.stdout),
        String::from_utf8_lossy(&r2.stderr)
    );
    let xir_path = out_v02.join("k1_full.FullKeep.xir");
    let xir = fs::read_to_string(&xir_path).unwrap();

    // x xir 校验与打印往返
    let chk = Command::new(&x).args(["xir"]).arg(&xir_path).output().unwrap();
    assert_eq!(chk.status.code(), Some(0), "x xir 失败:\n{}", String::from_utf8_lossy(&chk.stderr));
    let (unit, diags) = x_xir::check(&xir);
    assert!(diags.is_empty(), "x_xir::check 失败: {diags:?}");
    let printed = x_xir::print(&unit);
    let (_unit2, diags2) = x_xir::check(&printed);
    assert!(diags2.is_empty(), "打印往返后校验失败: {diags2:?}");

    // var 没有 keep 行；每个 keep 有行，migrate 有行
    assert!(!xir.contains("keep scratch"), "var 不应生成 keep 行:\n{xir}");
    assert!(xir.contains("keep score "), "{xir}");
    assert!(xir.contains("keep bounded "), "{xir}");
    assert!(xir.contains("migrate bounded "), "{xir}");
    // distinct 写底层类型 I64；递归类型写 ^0（或 ^n）
    assert!(xir.contains("shape \"I64\""), "Score 应写底层类型 I64:\n{xir}");
    assert!(xir.contains("^0") || xir.contains("^1"), "递归 Node 应含 ^n:\n{xir}");
    // bounded 带限制：in 与 migrate 函数里应有 host.report 与 cancel
    assert!(xir.contains("host.report") && xir.contains("cancel"), "带限制的 keep 应生成入口限制检查:\n{xir}");

    // 0.1 降级没有 keep / migrate 行
    let out_v01 = dir.join("out_v01");
    let r1 = Command::new(&x)
        .args(["lower", "--xir", "0.1"])
        .arg(&src)
        .args(["--out"])
        .arg(&out_v01)
        .output()
        .unwrap();
    assert_eq!(r1.status.code(), Some(0));
    let xir01 = fs::read_to_string(out_v01.join("k1_full.FullKeep.xir")).unwrap();
    assert!(!xir01.contains("\n    keep ") && !xir01.contains("\n    migrate "), "0.1 不应有 keep/migrate 行:\n{xir01}");

    // 2. 记录改名后结构文本不变
    let ren_a = dir.join("ren_a.x");
    let ren_b = dir.join("ren_b.x");
    fs::write(&ren_a, "record OldRec {\n    a: I64\n    b: String\n}\n/// s\nstrand S @1 {\n    keep k: OldRec = OldRec { a: 1, b: \"x\" }\n    weave {\n        log(\"\\{k.a}\")\n    }\n}\n").unwrap();
    fs::write(&ren_b, "record NewRec {\n    a: I64\n    b: String\n}\n/// s\nstrand S @2 {\n    keep k: NewRec = NewRec { a: 1, b: \"x\" }\n    weave {\n        log(\"\\{k.a}\")\n    }\n}\n").unwrap();
    let out_ra = dir.join("out_ra");
    let out_rb = dir.join("out_rb");
    assert_eq!(Command::new(&x).args(["lower"]).arg(&ren_a).args(["--out"]).arg(&out_ra).output().unwrap().status.code(), Some(0));
    assert_eq!(Command::new(&x).args(["lower"]).arg(&ren_b).args(["--out"]).arg(&out_rb).output().unwrap().status.code(), Some(0));
    let xa = fs::read_to_string(out_ra.join("ren_a.S.xir")).unwrap();
    let xb = fs::read_to_string(out_rb.join("ren_b.S.xir")).unwrap();
    let extract_shape = |s: &str| -> String {
        let line = s.lines().find(|l| l.trim_start().starts_with("keep k ")).unwrap();
        let i = line.find("shape \"").unwrap();
        let rest = &line[i + 7..];
        rest[..rest.find('"').unwrap()].to_owned()
    };
    assert_eq!(extract_shape(&xa), extract_shape(&xb), "记录改名后结构文本应一致");

    // 3. 来源和 keep 结构相同（名字不同）报 X1103；两个 migrate 来源结构相同报 X1103
    let same_shape = dir.join("same_shape.x");
    fs::write(
        &same_shape,
        r#"record A {
    n: I64
}
record B {
    n: I64
}
/// s
strand S @2 {
    keep k: B = B { n: 0 }
    migrate k from A as old {
        return B { n: old.n }
    }
    weave {
        log("\{k.n}")
    }
}
"#,
    )
    .unwrap();
    let res_same = Command::new(&x).args(["lower"]).arg(&same_shape).args(["--out"]).arg(dir.join("out_same")).output().unwrap();
    assert_ne!(res_same.status.code(), Some(0));
    let msg_same = format!("{}{}", String::from_utf8_lossy(&res_same.stdout), String::from_utf8_lossy(&res_same.stderr));
    assert!(msg_same.contains("X1103"), "来源与 keep 结构相同应报 X1103:\n{msg_same}");

    let dup_mig_shape = dir.join("dup_mig_shape.x");
    fs::write(
        &dup_mig_shape,
        r#"record A {
    n: I32
}
record B {
    n: I32
}
/// s
strand S @2 {
    keep k: I64 = 0
    migrate k from A as old {
        return widen(old.n)
    }
    migrate k from B as old {
        return widen(old.n)
    }
    weave {
        log("\{k}")
    }
}
"#,
    )
    .unwrap();
    let res_dup = Command::new(&x).args(["lower"]).arg(&dup_mig_shape).args(["--out"]).arg(dir.join("out_dup")).output().unwrap();
    assert_ne!(res_dup.status.code(), Some(0));
    let msg_dup = format!("{}{}", String::from_utf8_lossy(&res_dup.stdout), String::from_utf8_lossy(&res_dup.stderr));
    assert!(msg_dup.contains("X1103"), "两个 migrate 来源结构相同应报 X1103:\n{msg_dup}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn k1_c2_handwritten_xir_keep_and_migrate_errors() {
    // 1. 0.1 单元里写 keep 报 X1013
    let v01 = r#"xir 0.1
unit "k.V01"
strand "k.V01" @1 {
    state size 16 align 8
    weave @k.V01.weave frame 4 align 4
    keep x "I64" at 0 flag 8 shape "I64" out @k.V01.out in @k.V01.in
}
func @k.V01.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
func @k.V01.out(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
func @k.V01.in(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
"#;
    let (_, d01) = x_xir::check(v01);
    assert!(d01.iter().any(|d| d.code == "X1013"), "0.1 写 keep 应报 X1013: {d01:?}");

    // 2. 0.2 各种非法 keep/migrate：重复 keep、越界/重叠、非 entry、无对应 keep、同结构 migrate
    let bad_v02 = r#"xir 0.2
unit "k.Bad"
strand "k.Bad" @1 {
    state size 16 align 8
    weave @k.Bad.weave frame 4 align 4
    keep x "I64" at 0 flag 8 shape "I64" out @k.Bad.not_entry in @k.Bad.in
    keep x "I64" at 4 flag 4 shape "I64" out @k.Bad.out in @k.Bad.in
    migrate x shape "I64" @k.Bad.in
    migrate nope shape "I32" @k.Bad.in
}
func @k.Bad.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
func @k.Bad.not_entry(ptr, ptr, ptr) -> (i32) {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
func @k.Bad.out(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
func @k.Bad.in(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
"#;
    let (_, d02) = x_xir::check(bad_v02);
    assert!(d02.iter().any(|d| d.code == "X1008"), "非 entry 应报 X1008: {d02:?}");
    assert!(d02.iter().any(|d| d.code == "X1010"), "未对齐/重叠应报 X1010: {d02:?}");
    assert!(d02.iter().any(|d| d.code == "X1011"), "重复 keep / 无对应 keep / 同结构 migrate 应报 X1011: {d02:?}");
}
