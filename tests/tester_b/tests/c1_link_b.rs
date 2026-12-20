//! C1 B1、B2、B4、B5：描述符、PE、错误路径、重复构建。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

mod common;

use common::c1::*;
use std::process::Command;
use x_runtime::mapper::MappedImage;

const DESC: &str = r#"
xir 0.1
unit "demo.Desc"

iface "demo.Need" @1 {
    fn ping() -> "I64"
    act touch(n: "I64") -> "Unit"
}

iface "demo.Opt" @2 {
    fn note(text: "String") -> "Unit"
}

iface "demo.Give" @3 {
    fn get() -> "I64"
    act put(n: "I64") -> "I64" commutes
    fn burn() -> "Unit" uses fire
}

strand "demo.Desc" @1 {
    state size 8 align 8
    need req "demo.Need" @1
    need opt "demo.Opt" @2 optional
    give out "demo.Give" @3
    weave @demo.Desc.weave frame 4 align 4
    tool ask() -> "I64" entry @demo.Desc.ask
    act req.touch
}

func @demo.Desc.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.Desc.ask(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 7
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Desc.get(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 1
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Desc.put(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v1, 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Desc.put.backward(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}

func @demo.Desc.burn(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
"#;

const DESC_PLAIN: &str = r#"
xir 0.1
unit "demo.Plain"

iface "demo.Give" @3 {
    fn get() -> "I64"
    act put(n: "I64") -> "I64"
    fn burn() -> "Unit"
}

strand "demo.Plain" @1 {
    state size 0 align 1
    give out "demo.Give" @3
    weave @demo.Plain.weave frame 4 align 4
}

func @demo.Plain.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.Plain.get(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 1
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Plain.put(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v1, 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Plain.put.backward(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}

func @demo.Plain.burn(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
"#;

const V5_ONLY: &str = r#"
xir 0.1
unit "demo.State"

strand "demo.State" @1 {
    state size 8 align 8
    weave @demo.State.weave frame 4 align 4
}

func @demo.State.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;

const NATIVE: &str = r#"
xir 0.1
unit "demo.Native"

extern func @native.fmt_f64(ptr, f64) -> (ptr, i64)

strand "demo.Native" @1 {
    state size 0 align 1
    weave @demo.Native.weave frame 4 align 4
}

func @demo.Native.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;

const HELLO: &str = include_str!("../../../compiler/codegen/examples/hello.xir");

#[test]
fn b1_descriptor_ports_layout_and_fingerprint_chain() {
    let dir = workdir("b1");
    let path = build_in(&dir, "desc.xs", DESC);
    let img = map(&path);
    unsafe {
        let desc = header(&img);
        assert_eq!(desc.abi_version, 5);
        assert_eq!(xstr(desc.name), "demo.Desc");
        assert_eq!(desc.frame_size, 4);
        assert_eq!(desc.frame_align, 4);

        let needs = ports(desc.needs, desc.needs_len);
        assert_eq!(needs.len(), 2);
        assert_eq!(needs[0].key, "req");
        assert_eq!(needs[0].iface, "demo.Need");
        assert_eq!(needs[0].major, 1);
        assert_eq!(needs[1].key, "opt?");
        assert_eq!(needs[1].iface, "demo.Opt");
        assert_eq!(needs[1].major, 2);

        let gives = ports(desc.gives, desc.gives_len);
        assert_eq!(gives.len(), 1);
        assert_eq!(gives[0].key, "out");
        assert_eq!(gives[0].iface, "demo.Give");
        assert_eq!(gives[0].major, 3);

        for (text_iface, view) in [
            ("demo.Need", &needs[0]),
            ("demo.Opt", &needs[1]),
            ("demo.Give", &gives[0]),
        ] {
            let expect = abi_fields(DESC, text_iface);
            assert_eq!(view.fields, expect, "{text_iface} 字段表应与 Iface::abi_fields() 一致");
            assert_eq!(
                view.chain,
                expected_chain(&view.iface, view.major, &view.fields),
                "{text_iface} 指纹链应与 fp_field 一致"
            );
        }

        let give = &gives[0].fields;
        assert_eq!(give[0], ("this".into(), "ptr".into(), 0, 8));
        assert_eq!(give[1].0, "get");
        assert_eq!(give[2].0, "put");
        assert_eq!(give[2].1, "act(n: I64) -> I64 commutes");
        assert_eq!(give[3].0, "put.backward");
        assert_eq!(give[3].1, "backward(n: I64, result: I64)");
        assert_eq!(give[4].0, "burn");
        assert_eq!(give[4].1, "fn() -> Unit uses fire");

        let ext = v5(&img);
        assert_eq!(ext.version, 1);
        assert_eq!(ext.state_size, 8);
        assert_eq!(ext.state_align, 8);
        let rows = rows(&img);
        assert!(rows.iter().any(|r| r.0 == x_abi::v5::NEED && r.2 == "req" && r.3 == "demo.Need" && r.4 == 1 && r.1 & 1 == 0));
        assert!(rows.iter().any(|r| r.0 == x_abi::v5::NEED && r.2 == "opt" && r.1 & 1 == 1));
        assert!(rows.iter().any(|r| r.0 == x_abi::v5::TOOL && r.2 == "ask" && r.3.contains("I64")));
        assert!(rows.iter().any(|r| r.0 == x_abi::v5::ACT && r.2 == "req" && r.3 == "touch"));
    }

    let plain = build_in(&dir, "plain.xs", DESC_PLAIN);
    let plain_img = map(&plain);
    unsafe {
        let desc = header(&plain_img);
        let gives = ports(desc.gives, desc.gives_len);
        let fancy = {
            let img = map(&path);
            let d = header(&img);
            ports(d.gives, d.gives_len)
        };
        assert_ne!(
            gives[0].chain, fancy[0].chain,
            "commutes 和 uses fire 变化后指纹链应不同"
        );
        assert_eq!(gives[0].fields[2].1, "act(n: I64) -> I64");
        assert_eq!(gives[0].fields[4].1, "fn() -> Unit");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b2_pe_constraints_and_validate_image_rejects_damage() {
    let dir = workdir("b2");
    let path = build_in(&dir, "hello.xs", HELLO);
    let bytes = std::fs::read(&path).unwrap();
    x_link::validate_image(&bytes).expect("完好镜像应通过静态检查");

    let img = map(&path);
    let info = img.info();
    assert_eq!(info.exports.len(), 1);
    assert_eq!(info.exports[0].0, "x_strand_v0");
    assert!(info.relocations > 0, "应有基址重定位");
    assert!(info.sections.iter().any(|s| s.protect == "r-x"));
    assert!(
        info.sections.iter().all(|s| s.protect != "rwx" && !s.protect.contains('w') || s.protect != "rwx"),
        "不应有可写可执行节：{:?}",
        info.sections
    );
    for s in &info.sections {
        assert!(!s.protect.contains('w') || !s.protect.contains('x'), "节 {} 权限 {}", s.name, s.protect);
    }

    let truncated = &bytes[..bytes.len() / 3];
    assert!(x_link::validate_image(truncated).is_err());
    assert!(MappedImage::from_bytes(truncated).is_err());

    let mut smashed = bytes.clone();
    smashed[0] = 0;
    smashed[1] = 0;
    assert!(x_link::validate_image(&smashed).is_err());
    assert!(MappedImage::from_bytes(&smashed).is_err());

    let mut no_reloc = bytes.clone();
    // PE32+ optional header 的 DataDirectory 从 112 起，基址重定位是第 6 项。
    let pe = u32::from_le_bytes(no_reloc[0x3c..0x40].try_into().unwrap()) as usize;
    let reloc_dir = pe + 24 + 112 + 5 * 8;
    no_reloc[reloc_dir..reloc_dir + 8].fill(0);
    assert!(x_link::validate_image(&no_reloc).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b4_v4_rejects_v5_features_and_link_errors_keep_old_image() {
    let dir = workdir("b4");
    let v5 = unit(V5_ONLY);
    let err = x_codegen::build_v4(&v5, &dir.join("state.xs")).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("v4") || msg.contains("state"), "{msg}");

    let native = unit(NATIVE);
    let err = x_codegen::build_v4(&native, &dir.join("native.xs")).unwrap_err();
    let msg = format!("{err:#}");
    assert!(msg.contains("v4") || msg.contains("extern") || msg.contains("原生"), "{msg}");

    let keep = dir.join("keep.xs");
    std::fs::write(&keep, b"OLD-IMAGE").unwrap();
    let bad = x_codegen::build(&unit(HELLO), &dir.join("out.obj"));
    assert!(bad.is_err(), "库接口写到 .obj 扩展名应失败");
    assert_eq!(std::fs::read(&keep).unwrap(), b"OLD-IMAGE");

    let bin = xir_build_bin();
    assert!(bin.is_file(), "找不到 {}", bin.display());
    let src = dir.join("hello.xir");
    std::fs::write(&src, HELLO).unwrap();

    let bad_ext = Command::new(&bin)
        .args([src.as_os_str(), dir.join("hello.bin").as_os_str()])
        .output()
        .unwrap();
    assert!(!bad_ext.status.success());

    let missing_lld = Command::new(&bin)
        .env("X_RUST_LLD", dir.join("no-such-lld.exe"))
        .args([src.as_os_str(), keep.as_os_str()])
        .output()
        .unwrap();
    assert!(!missing_lld.status.success());
    assert_eq!(std::fs::read(&keep).unwrap(), b"OLD-IMAGE", "链接失败后旧镜像应保持不变");

    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".x-link-"))
        .collect();
    assert!(leftovers.is_empty(), "失败后应清掉链接临时目录：{leftovers:?}");

    let spaced = dir.join("out dir").join("你好.xs");
    std::fs::create_dir_all(spaced.parent().unwrap()).unwrap();
    let ok = Command::new(&bin)
        .args([src.as_os_str(), spaced.as_os_str()])
        .output()
        .unwrap();
    assert!(ok.status.success(), "{}", String::from_utf8_lossy(&ok.stderr));
    x_link::validate_image(&std::fs::read(&spaced).unwrap()).unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b5_same_input_rebuilds_identical_image() {
    let dir = workdir("b5");
    let a = dir.join("a.xs");
    let b = dir.join("b.xs");
    build_xs(HELLO, &a);
    build_xs(HELLO, &b);
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());

    let desc = build_in(&dir, "desc.xs", DESC);
    let desc2 = dir.join("desc2.xs");
    build_xs(DESC, &desc2);
    assert_eq!(std::fs::read(&desc).unwrap(), std::fs::read(&desc2).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}
