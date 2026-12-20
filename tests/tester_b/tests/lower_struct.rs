//! M3 L1–L8：降级生成的函数名、单元划分、外部函数和命令行输出文件名。

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn case(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("cases").join("m3").join(rel)
}

fn lower(path: &Path) -> x_lower::Lowered {
    let name = path.to_string_lossy().into_owned();
    let prog = x_sema::load_program(&[&name]).unwrap_or_else(|e| panic!("读入 {}：{e}", path.display()));
    assert!(
        prog.report.diags.is_empty(),
        "{} 有检查错误：{:?}",
        path.display(),
        prog.report.diags
    );
    let out = x_lower::lower(&prog);
    assert!(out.invalid.is_empty(), "{} 生成的 XIR 没通过校验：{:?}", path.display(), out.invalid);
    out
}

fn printed(path: &Path) -> Vec<(String, bool, String)> {
    lower(path)
        .units
        .iter()
        .map(|u| (u.name.clone(), u.library, x_xir::print(u)))
        .collect()
}

fn unit<'a>(units: &'a [(String, bool, String)], name: &str) -> &'a str {
    units
        .iter()
        .find(|(n, _, _)| n == name)
        .map(|(_, _, text)| text.as_str())
        .unwrap_or_else(|| panic!("没有单元 {name}，实际有 {:?}", units.iter().map(|u| &u.0).collect::<Vec<_>>()))
}

fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[test]
fn function_names_encode_hyphen_and_print_roundtrips() {
    let units = printed(&case("l01-fn/002-int.x"));
    assert_eq!(units.len(), 1);
    assert_eq!(units[0].0, "002_2d_int");
    assert!(units[0].1, "单文件模块应生成库单元");
    assert!(units[0].2.contains("func @002_2d_int.f("), "{}", units[0].2);
    let (again, diags) = x_xir::check(&units[0].2);
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(x_xir::print(&again), units[0].2);
}

#[test]
fn unused_function_stays_in_the_library_unit() {
    let units = printed(&case("l01-fn/016-unused-fn.x"));
    let text = unit(&units, "016_2d_unused_2d_fn");
    assert!(text.contains("func @016_2d_unused_2d_fn.spare("), "{text}");
    assert!(text.contains("func @016_2d_unused_2d_fn.f("), "{text}");
}

#[test]
fn wait_in_a_plain_function_lowers_to_host_sleep() {
    let units = printed(&case("l02-num/018-wait.x"));
    let text = unit(&units, "018_2d_wait");
    assert!(text.contains("host.sleep"), "{text}");
}

#[test]
fn method_eq_and_copy_use_the_agreed_helper_names() {
    let method = printed(&case("l03-data/006-method.x"));
    assert!(unit(&method, "006_2d_method").contains("func @006_2d_method.Point.sum("));

    let eq = printed(&case("l03-data/009-record-eq.x"));
    assert!(unit(&eq, "009_2d_record_2d_eq").contains("func @x.eq."));

    let copy = printed(&case("l03-data/011-copy.x"));
    assert!(unit(&copy, "011_2d_copy").contains("func @x.clone."));
}

#[test]
fn type_table_is_only_in_the_strand_unit() {
    let library = printed(&case("l03-data/001-record.x"));
    let lib = unit(&library, "001_2d_record");
    assert!(!lib.lines().any(|l| l.starts_with("type ")), "库单元不应有类型表：{lib}");

    let strand = printed(&case("l03-data/014-pack-type"));
    let text = unit(&strand, "demo.Box");
    assert!(
        text.lines().any(|l| l.starts_with("type ") && l.contains("Point")),
        "工具签名用到的记录应写进线单元的类型表：{text}"
    );
}

#[test]
fn float_and_string_case_declare_native_externs() {
    let f64 = printed(&case("l04-text/005-float.x"));
    assert!(unit(&f64, "005_2d_float").contains("extern func @native.fmt_f64(ptr, f64) -> (ptr, i64)"));

    let f32 = printed(&case("l04-text/027-f32.x"));
    assert!(unit(&f32, "027_2d_f32").contains("extern func @native.fmt_f32(ptr, f32) -> (ptr, i64)"));

    let text = printed(&case("l04-text/023-trim-case.x"));
    let body = unit(&text, "023_2d_trim_2d_case");
    assert!(body.contains("extern func @native.str_trim(ptr, ptr, i64) -> (ptr, i64)"));
    assert!(body.contains("extern func @native.str_upper(ptr, ptr, i64) -> (ptr, i64)"));
    assert!(body.contains("extern func @native.str_lower(ptr, ptr, i64) -> (ptr, i64)"));
}

#[test]
fn generic_instances_are_named_and_emitted_once() {
    let two = printed(&case("l07-generic/001-two-types.x"));
    let text = unit(&two, "001_2d_two_2d_types");
    assert!(text.contains("func @001_2d_two_2d_types.id.I64_a9268386("), "{text}");
    assert!(text.contains("func @001_2d_two_2d_types.id.String_604f4858("), "{text}");

    let twice = printed(&case("l07-generic/002-same-twice.x"));
    let text = unit(&twice, "002_2d_same_2d_twice");
    assert_eq!(count(text, "func @002_2d_same_2d_twice.id.I64_a9268386("), 1, "{text}");

    let unused = printed(&case("l07-generic/003-unused.x"));
    let text = unit(&unused, "003_2d_unused");
    assert!(!text.contains(".id."), "没用到的泛型函数不应生成实例：{text}");

    let only = printed(&case("l07-generic/008-only-generic.x"));
    assert!(only.is_empty(), "只有泛型函数的模块不应生成库单元：{only:?}");
}

#[test]
fn test_files_do_not_enter_library_units() {
    let single = printed(&case("l08-unit/002-hyphen_test.x"));
    assert!(single.is_empty(), "测试文件不应生成库单元：{single:?}");

    let pack = printed(&case("l08-unit/005-test-file"));
    let text = unit(&pack, "demo");
    assert!(text.contains("func @demo.add("), "{text}");
    assert!(!text.contains("test"), "{text}");
}

#[test]
fn strand_unit_copies_functions_from_other_modules_and_packages() {
    let pack = printed(&case("l08-unit/003-pack-use"));
    let strand = unit(&pack, "demo.Box");
    assert!(strand.contains("func @demo.math.twice("), "线单元应复制用到的别的模块的函数：{strand}");
    assert!(unit(&pack, "demo.math").contains("func @demo.math.twice("));

    let dep = printed(&case("l08-unit/004-depend"));
    let strand = unit(&dep, "app.Box");
    assert!(strand.contains("func @lib.inc("), "线单元应复制依赖包里的函数：{strand}");
    assert!(unit(&dep, "lib").contains("func @lib.inc("));
}

#[test]
fn lower_out_writes_one_file_per_unit() {
    let bin = {
        let name = if cfg!(windows) { "x.exe" } else { "x" };
        if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
            PathBuf::from(dir).join("debug").join(name)
        } else {
            repo().join("target").join("debug").join(name)
        }
    };
    assert!(bin.is_file(), "找不到已构建的 {}", bin.display());
    let out = std::env::temp_dir().join(format!("x-m3-lower-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let src = case("l01-fn/002-int.x");
    let status = Command::new(&bin)
        .args([
            "lower",
            &src.to_string_lossy(),
            "--out",
            &out.to_string_lossy(),
        ])
        .current_dir(repo())
        .status()
        .unwrap_or_else(|e| panic!("启动 x lower：{e}"));
    assert!(status.success(), "x lower --out 失败：{status}");
    let written = out.join("002_2d_int.xir");
    assert!(written.is_file(), "应写出 {}", written.display());
    let text = std::fs::read_to_string(&written).unwrap();
    assert!(text.contains("unit \"002_2d_int\" library"), "{text}");
    let _ = std::fs::remove_dir_all(&out);
}
