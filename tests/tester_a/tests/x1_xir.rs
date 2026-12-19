//! X1（X4 Iface::abi_fields、X1 BOM、X11 打印与特殊小数往返、X12 CLI 与健壮性）跨平台测试。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_x1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn x1_bom_at_file_start_accepted() {
    let src = "\u{feff}xir 0.1\nunit \"m.S\"\n\nstrand \"m.S\" @1 {\n    state size 0 align 1\n    weave @m.S.weave frame 4 align 4\n}\n\nfunc @m.S.weave(ptr) -> (i32) step {\nb0(v0: ptr):\n    v1 = iconst.i32 0\n    return v1\n}\n";
    let (unit, diags) = x_xir::check(src);
    assert!(diags.is_empty(), "带 UTF-8 BOM 的 XIR 应通过: {:?}", diags);
    assert_eq!(unit.name, "m.S");
}

#[test]
fn x4_iface_abi_fields_layout_and_backward_unit_omits_result() {
    let src = r#"xir 0.1
unit "m.S"

iface "m.Api" @1 {
    fn read(id: "I64") -> "String"
    act mark(k: "String") -> "I64" commutes
    act track(name: "String") -> "Unit"
}

strand "m.S" @1 {
    state size 0 align 1
    weave @m.S.weave frame 4 align 4
}

func @m.S.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;
    let (unit, diags) = x_xir::check(src);
    assert!(diags.is_empty(), "{:?}", diags);
    let iface = &unit.ifaces[0];
    let fields = iface.abi_fields();

    // this + read + mark.forward + mark.backward + track.forward + track.backward = 6 个字段
    assert_eq!(fields.len(), 6, "fields: {:?}", fields);
    for (i, f) in fields.iter().enumerate() {
        assert_eq!(f.offset, i * 8);
        assert_eq!(f.size, 8);
    }
    assert_eq!(fields[0].name, "this");
    assert_eq!(fields[0].ty, "ptr");
    assert_eq!(fields[1].name, "read");
    assert_eq!(fields[1].ty, "fn(id: I64) -> String");
    assert_eq!(fields[2].name, "mark");
    assert!(fields[2].ty.contains("commutes"), "{}", fields[2].ty);
    assert_eq!(fields[3].name, "mark.backward");
    assert!(
        fields[3].ty.contains("I64"),
        "返回非 Unit 时 backward 应包含 result 类型: {}",
        fields[3].ty
    );
    assert_eq!(fields[4].name, "track");
    assert_eq!(fields[5].name, "track.backward");
    assert!(
        !fields[5].ty.contains("Unit") && !fields[5].ty.contains("result"),
        "返回 Unit 时 backward 不应写 result: {}",
        fields[5].ty
    );
}

#[test]
fn x11_print_special_floats_hex_offsets_bytes_and_roundtrip() {
    let src = r#"xir 0.1
unit "m.S"

membrane "m.Mem" @1 {
    from shared "Local\\m"
    field a: "U8" at 16 read
}

data @m.raw = bytes "00ff0a"

strand "m.S" @1 {
    state size 0 align 1
    weave @m.S.weave frame 4 align 4
}

func @m.S.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = fconst.f64 nan
    v2 = fconst.f64 inf
    v3 = fconst.f64 -inf
    v4 = fconst.f64 -0.0
    v5 = fconst.f64 1e-5
    v6 = iconst.i32 0
    return v6
}
"#;
    let (unit1, diags1) = x_xir::check(src);
    assert!(diags1.is_empty(), "{:?}", diags1);
    let printed1 = x_xir::print(&unit1);
    assert!(printed1.contains("at 0x10"), "膜偏移应打印为十六进制:\n{printed1}");
    assert!(printed1.contains("bytes \"00ff0a\""), "bytes 数据应保留:\n{printed1}");
    assert!(printed1.contains("nan") && printed1.contains("inf") && printed1.contains("-inf") && printed1.contains("-0.0"));

    let (unit2, diags2) = x_xir::check(&printed1);
    assert!(diags2.is_empty(), "打印后再读入不应报错: {:?}", diags2);
    let printed2 = x_xir::print(&unit2);
    assert_eq!(printed1, printed2, "二次打印结果必须一致");
}

#[test]
fn x11_x12_cli_print_json_dir_exit_codes_and_error_suppresses_print() {
    let bin = x_bin();
    assert!(bin.exists(), "请先构建 x: {:?}", bin);
    let dir = temp_dir("cli");
    let sub = dir.join("nested");
    fs::create_dir_all(&sub).unwrap();

    let ok_file = dir.join("ok.xir");
    fs::write(
        &ok_file,
        "xir 0.1\nunit \"m.S\"\nstrand \"m.S\" @1 {\n    state size 0 align 1\n    weave @m.S.w frame 4 align 4\n}\nfunc @m.S.w(ptr) -> (i32) step {\nb0(v0: ptr):\n    v1 = iconst.i32 0\n    return v1\n}\n",
    )
    .unwrap();

    let bad_file = sub.join("bad.xir");
    fs::write(&bad_file, "xir 0.2\nunit \"m.S\"\n").unwrap();

    // 1. 合法文件 --print -> 退出码 0，输出规范文本
    let out_print = Command::new(&bin)
        .args(["xir", "--print"])
        .arg(&ok_file)
        .output()
        .unwrap();
    assert_eq!(out_print.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out_print.stdout).starts_with("xir 0.1"));

    // 2. 错误文件 --print -> 退出码 1，不打印单元文本
    let out_bad_print = Command::new(&bin)
        .args(["xir", "--print"])
        .arg(&bad_file)
        .output()
        .unwrap();
    assert_eq!(out_bad_print.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&out_bad_print.stdout).contains("xir 0.1"));

    // 3. 目录递归 + --json -> 退出码 1，每条诊断一行 JSON
    let out_dir = Command::new(&bin)
        .args(["xir", "--json"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out_dir.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out_dir.stdout);
    assert!(stdout.contains("\"code\":\"X1013\"") && stdout.contains("bad.xir"), "{stdout}");

    // 4. 不存在的文件 -> 退出码 2
    let out_missing = Command::new(&bin)
        .args(["xir"])
        .arg(dir.join("nope.xir"))
        .output()
        .unwrap();
    assert_eq!(out_missing.status.code(), Some(2));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn x12_mutated_xir_never_panics_or_hangs() {
    let samples = [
        "",
        "xir",
        "xir 0.1\nunit",
        "xir 0.1\nunit \"m\"\ntype \"m.A\" record size",
        "xir 0.1\nunit \"m\"\nfunc @f(ptr) -> (i32) step {\nb0(v0: ptr):\n    v1 = iadd\n",
        "xir 0.1\nunit \"m\"\nfunc @f() -> () {\nb0:\n    switch v0, b0, [0: , : b0]\n}\n",
        "xir 0.1\nunit \"m\"\nstrand \"m\" @1 { tool t() -> \"Preview[\" }\n",
        "xir 0.1\nunit \"m\"\ndata @a = bytes \"zz\"\n",
        "\x00\x01\x02xir 0.1\n",
    ];
    for s in samples {
        let _ = x_xir::check(s);
    }
}
