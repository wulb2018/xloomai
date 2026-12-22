//! N2 R3（XIR）与 R4（x_xir::wire 接口描述与版本兼容核对）。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use x_xir::wire::{Decl, MAX_TEXT, compatible};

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
    let p = std::env::temp_dir().join(format!("x_tester_b_n2_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- R3: XIR ---

#[test]
fn n2_r3_xir_remote_roundtrip_errors_limits_and_lower() {
    // 1. 手写 xir 0.2 remote 单元：读入、校验、打印再读入不变（含 uses fire）
    let valid_src = r#"xir 0.2
unit "m.S" library

type "m.Item" record size 16 align 8 {
    name: "String" @0
}

iface "m.S" @1 remote {
    fn get(id: "I64") -> "m.Item"
    fn ping(msg: "String") -> "Unit" uses fire
}
"#;
    let (u1, d1) = x_xir::check(valid_src);
    assert!(d1.is_empty(), "合法 xir 0.2 remote 单元不应报错: {d1:?}");
    let printed = x_xir::print(&u1);
    let (u2, d2) = x_xir::check(&printed);
    assert!(d2.is_empty(), "打印再读入不应报错: {d2:?}");
    assert_eq!(u1, u2, "打印再读入应完全一致");

    // 2. xir 0.1 里写 remote 报 X1013
    let v01 = r#"xir 0.1
unit "m.Old" library

iface "m.Old" @1 remote {
    fn ping() -> "Unit"
}
"#;
    let (_, d) = x_xir::check(v01);
    assert!(
        d.iter().any(|x| x.code == "X1013"),
        "xir 0.1 remote 应报 X1013，实际 {d:?}"
    );

    // 3. act 成员、uses pay 成员、直接 Preview、记录字段里藏 Preview -> 报 X1015
    for (label, src) in [
        (
            "act",
            r#"xir 0.2
unit "m.BadAct" library
iface "m.BadAct" @1 remote {
    act do_it() -> "Unit"
}
"#,
        ),
        (
            "pay",
            r#"xir 0.2
unit "m.BadPay" library
iface "m.BadPay" @1 remote {
    fn bill() -> "Unit" uses pay
}
"#,
        ),
        (
            "direct_preview",
            r#"xir 0.2
unit "m.BadPrev" library
iface "m.BadPrev" @1 remote {
    fn see() -> "Preview[I64]"
}
"#,
        ),
        (
            "nested_preview",
            r#"xir 0.2
unit "m.BadRecPrev" library
type "m.Wrap" record size 8 align 8 {
    p: "Preview[I64]" @0
}
iface "m.BadRecPrev" @1 remote {
    fn see() -> "m.Wrap"
}
"#,
        ),
    ] {
        let (_, diags) = x_xir::check(src);
        assert!(
            diags.iter().any(|x| x.code == "X1015"),
            "{label} 应报 X1015，实际 {diags:?}"
        );
    }

    // 4. 类型文本嵌套超过 64 层报 X1001
    let mut deep_ty = String::from("I64");
    for _ in 0..70 {
        deep_ty = format!("List[{deep_ty}]");
    }
    let deep_src = format!(
        "xir 0.2\nunit \"m.Deep\" library\niface \"m.Deep\" @1 remote {{\n    fn f() -> \"{deep_ty}\"\n}}\n"
    );
    let (_, diags) = x_xir::check(&deep_src);
    assert!(
        diags.iter().any(|x| x.code == "X1001"),
        "超过 64 层类型文本嵌套应报 X1001，实际 {diags:?}"
    );

    // 5. 几十个类型一个引用一个、每个再套几十层 List -> 报 X1010，x xir 不崩溃
    let mut chain = String::from("xir 0.2\nunit \"m.Chain\" library\n");
    for i in 0..20 {
        let mut inner = if i == 19 {
            "I64".to_string()
        } else {
            format!("m.T{}", i + 1)
        };
        for _ in 0..35 {
            inner = format!("List[{inner}]");
        }
        chain.push_str(&format!(
            "type \"m.T{i}\" record size 24 align 8 {{\n    v: \"{inner}\" @0\n}}\n"
        ));
    }
    chain.push_str("iface \"m.Chain\" @1 remote {\n    fn f() -> \"m.T0\"\n}\n");
    let (_, diags) = x_xir::check(&chain);
    assert!(
        diags.iter().any(|x| x.code == "X1010"),
        "超深类型引用链应报 X1010，实际 {diags:?}"
    );
    // 也通过 CLI `x xir` 验证不崩溃
    let dir = temp_dir("r3_chain");
    let chain_file = dir.join("chain.xir");
    fs::write(&chain_file, &chain).unwrap();
    let out = Command::new(x_bin())
        .args(["xir"])
        .arg(&chain_file)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "x xir 应正常退出 1 而不崩溃");

    // 6. 降级 spec/examples/acme_search：默认 xir 0.2 两个单元都有 remote 和用到的类型；--xir 0.1 无 remote 且过 x xir
    let acme = workspace_root().join("spec").join("examples").join("acme_search");
    let out02 = dir.join("out02");
    let r = Command::new(x_bin())
        .arg("lower")
        .arg(&acme)
        .arg("--out")
        .arg(&out02)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "lower acme_search 0.2 失败:\n{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let mut xir02_files = Vec::new();
    for ent in fs::read_dir(&out02).unwrap().flatten() {
        let p = ent.path();
        if p.extension().is_some_and(|e| e == "xir") {
            let txt = fs::read_to_string(&p).unwrap();
            assert!(txt.contains(" remote {"), "{:?} 应含 remote", p);
            assert!(txt.contains("acme_search.Hit"), "{:?} 应含 Hit 类型", p);
            assert!(
                txt.contains("acme_search.SearchErr"),
                "{:?} 应含 SearchErr 类型",
                p
            );
            xir02_files.push(p);
        }
    }
    assert_eq!(xir02_files.len(), 2, "acme_search 应降级出 2 个单元");

    let out01 = dir.join("out01");
    let r = Command::new(x_bin())
        .arg("lower")
        .arg(&acme)
        .args(["--xir", "0.1", "--out"])
        .arg(&out01)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "lower acme_search 0.1 失败:\n{}",
        String::from_utf8_lossy(&r.stderr)
    );
    for ent in fs::read_dir(&out01).unwrap().flatten() {
        let p = ent.path();
        if p.extension().is_some_and(|e| e == "xir") {
            let txt = fs::read_to_string(&p).unwrap();
            assert!(!txt.contains(" remote {"), "xir 0.1 不应含 remote: {:?}", p);
            let chk = Command::new(x_bin()).arg("xir").arg(&p).output().unwrap();
            assert_eq!(chk.status.code(), Some(0), "xir 0.1 单元应通过 x xir");
        }
    }

    let _ = fs::remove_dir_all(&dir);
}

// --- R4: 接口描述和版本核对 ---

#[test]
fn n2_r4_decl_of_parse_and_compatibility_matrix() {
    // 1. Decl::of 只带直接和间接用到的类型；不存在或非 remote 返回错误；text -> parse 往返一致
    let unit_src = r#"xir 0.2
unit "p.All" library

type "p.Leaf" record size 8 align 8 {
    x: "I64" @0
}
type "p.Mid" record size 8 align 8 {
    leaf: "p.Leaf" @0
}
type "p.Unused" record size 8 align 8 {
    z: "I64" @0
}
iface "p.Rem" @1 remote {
    fn f(m: "p.Mid") -> "Unit"
}
iface "p.Loc" @1 {
    fn g() -> "Unit"
}
"#;
    let (unit, diags) = x_xir::check(unit_src);
    assert!(diags.is_empty(), "{diags:?}");

    let decl = Decl::of(&unit, "p.Rem").expect("Decl::of p.Rem");
    let names: Vec<&str> = decl.types.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"p.Mid") && names.contains(&"p.Leaf"));
    assert!(!names.contains(&"p.Unused"), "不应包含未用到的类型");

    assert!(Decl::of(&unit, "p.Missing").is_err());
    assert!(Decl::of(&unit, "p.Loc").is_err());

    let text = decl.text();
    let parsed = Decl::parse(&text).expect("Decl::parse roundtrip");
    assert_eq!(parsed.text(), text, "text -> parse -> text 应完全一致");
    assert!(compatible(&decl, &parsed).is_ok());
    assert!(compatible(&parsed, &decl).is_ok());

    // 2. Decl::parse 拒绝各种非法输入
    // > 64 KiB
    let huge = format!(
        "xir 0.2\nunit \"p.H\" library\n// {}\niface \"p.H\" @1 remote {{\n    fn f() -> \"Unit\"\n}}\n",
        "a".repeat(MAX_TEXT + 10)
    );
    assert!(Decl::parse(&huge).is_err(), "超过 64 KiB 应拒绝");

    // > 256 个类型
    let mut too_many = String::from("xir 0.2\nunit \"p.M\" library\n");
    for i in 0..257 {
        too_many.push_str(&format!(
            "type \"p.T{i}\" record size 8 align 8 {{\n    v: \"I64\" @0\n}}\n"
        ));
    }
    too_many.push_str("iface \"p.M\" @1 remote {\n    fn f() -> \"Unit\"\n}\n");
    assert!(Decl::parse(&too_many).is_err(), "超过 256 个类型应拒绝");

    // xir 0.1
    assert!(
        Decl::parse("xir 0.1\nunit \"p.A\" library\niface \"p.A\" @1 {\n fn f() -> \"Unit\"\n}\n")
            .is_err()
    );
    // 带线头 / 函数 / 数据 / 膜
    assert!(
        Decl::parse(
            "xir 0.2\nunit \"p.S\"\niface \"p.S\" @1 remote {\n fn f() -> \"Unit\"\n}\nstrand \"p.S\" @1 {\n state size 0 align 1\n weave @w frame 4 align 4\n}\nfunc @w(ptr) -> (i32) step {\nb0(v0: ptr):\n v1 = iconst.i32 0\n return v1\n}\n"
        )
        .is_err()
    );
    assert!(
        Decl::parse(
            "xir 0.2\nunit \"p.D\" library\ndata @d = \"hi\"\niface \"p.D\" @1 remote {\n fn f() -> \"Unit\"\n}\n"
        )
        .is_err()
    );
    // 0 个接口 / 2 个接口
    assert!(Decl::parse("xir 0.2\nunit \"p.Zero\" library\n").is_err());
    assert!(
        Decl::parse(
            "xir 0.2\nunit \"p.Two\" library\niface \"p.A\" @1 remote {\n fn f() -> \"Unit\"\n}\niface \"p.B\" @1 remote {\n fn g() -> \"Unit\"\n}\n"
        )
        .is_err()
    );
    // 任意乱写文本（不崩溃）
    for junk in ["", "hello world", "{{{{", "xir 0.2\n\0\0", "iface \"a\" @99999999999999999999999"] {
        assert!(Decl::parse(junk).is_err());
    }

    // 3. compatible(caller, provider) 全矩阵
    let base = Decl::parse(
        r#"xir 0.2
unit "p.Svc" library

type "p.Id" distinct "I64"

type "p.Rec" record size 16 align 8 {
    a: "I64" @0
    b: "I64" @8
}

type "p.Ch" choice size 16 align 8 {
    empty
    val(x: "I64" @8)
}

iface "p.Svc" @1 remote {
    fn call(r: "List[Option[p.Rec]]", c: "p.Ch", id: "p.Id") -> "Unit"
}
"#,
    )
    .unwrap();

    // 3a. 兼容情况
    // 完全相同
    assert!(compatible(&base, &base).is_ok());

    // 提供方末尾多成员
    let prov_more_members = Decl::parse(
        r#"xir 0.2
unit "p.Svc" library
type "p.Id" distinct "I64"
type "p.Rec" record size 16 align 8 {
    a: "I64" @0
    b: "I64" @8
}
type "p.Ch" choice size 16 align 8 {
    empty
    val(x: "I64" @8)
}
iface "p.Svc" @1 remote {
    fn call(r: "List[Option[p.Rec]]", c: "p.Ch", id: "p.Id") -> "Unit"
    fn extra() -> "I64"
}
"#,
    )
    .unwrap();
    assert!(compatible(&base, &prov_more_members).is_ok());
    // 反向（调用方成员比提供方多）-> 不兼容
    assert!(compatible(&prov_more_members, &base).is_err());

    // 任一方的记录末尾多 Option 字段 + 选择分支末尾多 Option 字段（含原无数据分支）+ 选择末尾多分支
    let extended = Decl::parse(
        r#"xir 0.2
unit "p.Svc" library
type "p.Id" distinct "I64"
type "p.Rec" record size 32 align 8 {
    a: "I64" @0
    b: "I64" @8
    c: "Option[I64]" @16
}
type "p.Ch" choice size 32 align 8 {
    empty(note: "Option[String]" @8)
    val(x: "I64" @8, tag: "Option[I64]" @16)
    added(k: "I64" @8)
}
iface "p.Svc" @1 remote {
    fn call(r: "List[Option[p.Rec]]", c: "p.Ch", id: "p.Id") -> "Unit"
}
"#,
    )
    .unwrap();
    assert!(
        compatible(&base, &extended).is_ok(),
        "旧调用方 -> 新提供方（末尾 Option 与新分支）应兼容: {:?}",
        compatible(&base, &extended)
    );
    assert!(
        compatible(&extended, &base).is_ok(),
        "新调用方 -> 旧提供方（末尾 Option 与新分支）应兼容: {:?}",
        compatible(&extended, &base)
    );

    // 3b. 不兼容情况
    let mk = |unit_name: &str, id_ty: &str, rec_body: &str, ch_body: &str, iface_hdr: &str, member: &str| {
        format!(
            "xir 0.2\nunit \"{unit_name}\" library\ntype \"p.Id\" distinct \"{id_ty}\"\n{rec_body}\n{ch_body}\n{iface_hdr} {{\n    {member}\n}}\n"
        )
    };
    let rec_ok = "type \"p.Rec\" record size 16 align 8 {\n    a: \"I64\" @0\n    b: \"I64\" @8\n}";
    let ch_ok = "type \"p.Ch\" choice size 16 align 8 {\n    empty\n    val(x: \"I64\" @8)\n}";
    let hdr_ok = "iface \"p.Svc\" @1 remote";
    let mem_ok = "fn call(r: \"List[Option[p.Rec]]\", c: \"p.Ch\", id: \"p.Id\") -> \"Unit\"";

    let bad_cases: Vec<(&str, String)> = vec![
        ("name_diff", mk("p.Other", "I64", rec_ok, ch_ok, "iface \"p.Other\" @1 remote", mem_ok)),
        ("ver_diff", mk("p.Svc", "I64", rec_ok, ch_ok, "iface \"p.Svc\" @2 remote", mem_ok)),
        ("member_name_diff", mk("p.Svc", "I64", rec_ok, ch_ok, hdr_ok, "fn call2(r: \"List[Option[p.Rec]]\", c: \"p.Ch\", id: \"p.Id\") -> \"Unit\"")),
        ("param_name_diff", mk("p.Svc", "I64", rec_ok, ch_ok, hdr_ok, "fn call(rr: \"List[Option[p.Rec]]\", c: \"p.Ch\", id: \"p.Id\") -> \"Unit\"")),
        ("uses_fire_diff", mk("p.Svc", "I64", rec_ok, ch_ok, hdr_ok, "fn call(r: \"List[Option[p.Rec]]\", c: \"p.Ch\", id: \"p.Id\") -> \"Unit\" uses fire")),
        ("ret_diff", mk("p.Svc", "I64", rec_ok, ch_ok, hdr_ok, "fn call(r: \"List[Option[p.Rec]]\", c: \"p.Ch\", id: \"p.Id\") -> \"I64\"")),
        ("field_rename", mk("p.Svc", "I64", "type \"p.Rec\" record size 16 align 8 {\n    a: \"I64\" @0\n    b2: \"I64\" @8\n}", ch_ok, hdr_ok, mem_ok)),
        ("field_type_diff", mk("p.Svc", "I64", "type \"p.Rec\" record size 16 align 8 {\n    a: \"I64\" @0\n    b: \"U64\" @8\n}", ch_ok, hdr_ok, mem_ok)),
        ("field_reordered", mk("p.Svc", "I64", "type \"p.Rec\" record size 16 align 8 {\n    b: \"I64\" @0\n    a: \"I64\" @8\n}", ch_ok, hdr_ok, mem_ok)),
        ("extra_non_option_field", mk("p.Svc", "I64", "type \"p.Rec\" record size 24 align 8 {\n    a: \"I64\" @0\n    b: \"I64\" @8\n    c: \"I64\" @16\n}", ch_ok, hdr_ok, mem_ok)),
        ("variant_rename", mk("p.Svc", "I64", rec_ok, "type \"p.Ch\" choice size 16 align 8 {\n    empty\n    val2(x: \"I64\" @8)\n}", hdr_ok, mem_ok)),
        ("variant_reordered", mk("p.Svc", "I64", rec_ok, "type \"p.Ch\" choice size 16 align 8 {\n    val(x: \"I64\" @8)\n    empty\n}", hdr_ok, mem_ok)),
        ("distinct_underlying_diff", mk("p.Svc", "U64", rec_ok, ch_ok, hdr_ok, mem_ok)),
        ("record_vs_choice", mk("p.Svc", "I64", "type \"p.Rec\" choice size 16 align 8 {\n    a(v: \"I64\" @8)\n}", ch_ok, hdr_ok, mem_ok)),
    ];

    for (label, src) in &bad_cases {
        let other = Decl::parse(src).unwrap_or_else(|e| panic!("parse {label} failed: {e}"));
        assert!(
            compatible(&base, &other).is_err(),
            "{label} 应不兼容"
        );
    }
}
