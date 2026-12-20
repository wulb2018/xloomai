//! T2 P1、P2、P3、P7 跨平台包管理测试（x_pack: 清单语法、路径解析、锁文件、工作区隔离）。

use std::fs;
use std::path::{Path, PathBuf};
use x_pack::{manifest, resolve, Options};

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_t2_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn write_pack(dir: &Path, pack_content: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("x.pack"), pack_content).unwrap();
}

// --- T2 P1: 清单语法与位置（BOM、注释、版本要求、重复、错误/空选择器、多余字段 -> X0150） ---

#[test]
fn t2_p1_manifest_syntax_bom_comments_and_x0150_errors() {
    // 1. 合法清单：UTF-8 BOM + // 注释 + /// 文档 + 各种版本要求
    let ok_src = "\u{feff}// 文件头注释\npack app @1.2.3\n/// 应用包说明。\ndepend a @1 from path \"../a\"\ndepend b @1.2 from path \"../b\"\ndepend c @0.2.1 from path \"../c\"\n";
    let (m, diags) = manifest::parse(ok_src);
    assert!(diags.is_empty(), "合法清单不应报错: {:?}", diags);
    let m = m.unwrap();
    assert_eq!(m.name, "app");
    assert_eq!(m.deps.len(), 3);

    // 2. 重复依赖 -> X0150
    let dup = "pack app @1.0.0\ndepend a from path \"../a\"\ndepend a from path \"../b\"\n";
    let (_, d_dup) = manifest::parse(dup);
    assert!(
        d_dup.iter().any(|d| d.code == "X0150" && d.line == 3),
        "重复依赖应在第 3 行报 X0150: {:?}",
        d_dup
    );

    // 3. 错误选择器 -> X0150
    let bad_sel = "pack app @1.0.0\ndepend a from git \"https://example.com/a\" bogus \"v1\"\n";
    let (_, d_sel) = manifest::parse(bad_sel);
    assert!(
        d_sel.iter().any(|d| d.code == "X0150" && d.line == 2),
        "错误选择器应报 X0150: {:?}",
        d_sel
    );

    // 4. 空选择器 -> X0150
    let empty_sel = "pack app @1.0.0\ndepend a from git \"https://example.com/a\" tag \"\"\n";
    let (_, d_emp) = manifest::parse(empty_sel);
    assert!(
        d_emp.iter().any(|d| d.code == "X0150" && d.line == 2),
        "空选择器应报 X0150: {:?}",
        d_emp
    );

    // 5. 多余字段 -> X0150
    let extra = "pack app @1.0.0\ndepend a from path \"../a\" extra\n";
    let (_, d_ext) = manifest::parse(extra);
    assert!(
        d_ext.iter().any(|d| d.code == "X0150" && d.line == 2),
        "多余字段应报 X0150: {:?}",
        d_ext
    );
}

// --- T2 P2: 路径相对声明者解析（递归、菱形、名字/版本不符、缺失、循环 -> X0151/X0152） ---

#[test]
fn t2_p2_path_resolution_diamond_mismatches_missing_and_cycle() {
    let dir = temp_dir("p2_path");

    // 1. 菱形依赖 + 路径别名（root -> left -> shared, root -> right -> ./../shared）
    let root = dir.join("diamond").join("root");
    let left = dir.join("diamond").join("left");
    let right = dir.join("diamond").join("right");
    let shared = dir.join("diamond").join("shared");
    write_pack(&shared, "pack shared @1.2.0\n");
    write_pack(&left, "pack left @1.0.0\ndepend shared @1.1 from path \"../shared\"\n");
    write_pack(&right, "pack right @1.0.0\ndepend shared @1.2 from path \"./../shared\"\n");
    write_pack(
        &root,
        "pack root @1.0.0\ndepend left from path \"../left\"\ndepend right from path \"../right\"\n",
    );

    let res = resolve(&root, Options::default()).unwrap();
    assert!(res.dependency(&root, "left").is_some());
    assert!(res.dependency(&root, "right").is_some());
    assert!(res.dependency(&left, "shared").is_some());
    assert!(res.dependency(&right, "shared").is_some());

    // 2. 包名不符 -> X0151
    let bad_name_root = dir.join("bad_name").join("root");
    let bad_name_dep = dir.join("bad_name").join("dep");
    write_pack(&bad_name_dep, "pack real_name @1.0.0\n");
    write_pack(&bad_name_root, "pack root @1.0.0\ndepend wrong_name from path \"../dep\"\n");
    let err = format!("{:#}", resolve(&bad_name_root, Options::default()).unwrap_err());
    assert!(err.contains("X0151"), "包名不符应报 X0151: {err}");

    // 3. 主版本不符 -> X0151
    let bad_maj_root = dir.join("bad_maj").join("root");
    let bad_maj_dep = dir.join("bad_maj").join("dep");
    write_pack(&bad_maj_dep, "pack dep @2.0.0\n");
    write_pack(&bad_maj_root, "pack root @1.0.0\ndepend dep @1.0 from path \"../dep\"\n");
    let err = format!("{:#}", resolve(&bad_maj_root, Options::default()).unwrap_err());
    assert!(err.contains("X0151"), "主版本不符应报 X0151: {err}");

    // 4. 0.x 次版本不符 -> X0151
    let bad_zero_root = dir.join("bad_zero").join("root");
    let bad_zero_dep = dir.join("bad_zero").join("dep");
    write_pack(&bad_zero_dep, "pack dep @0.2.0\n");
    write_pack(&bad_zero_root, "pack root @1.0.0\ndepend dep @0.1 from path \"../dep\"\n");
    let err = format!("{:#}", resolve(&bad_zero_root, Options::default()).unwrap_err());
    assert!(err.contains("X0151"), "0.x 次版本不符应报 X0151: {err}");

    // 5. 缺失依赖 -> X0151
    let miss_root = dir.join("miss").join("root");
    write_pack(&miss_root, "pack root @1.0.0\ndepend ghost from path \"../ghost\"\n");
    let err = format!("{:#}", resolve(&miss_root, Options::default()).unwrap_err());
    assert!(err.contains("X0151"), "缺失依赖应报 X0151: {err}");

    // 6. 依赖环 -> X0152
    let cyc_a = dir.join("cyc").join("a");
    let cyc_b = dir.join("cyc").join("b");
    write_pack(&cyc_a, "pack a @1.0.0\ndepend b from path \"../b\"\n");
    write_pack(&cyc_b, "pack b @1.0.0\ndepend a from path \"../a\"\n");
    let err = format!("{:#}", resolve(&cyc_a, Options::default()).unwrap_err());
    assert!(err.contains("X0152"), "依赖环应报 X0152: {err}");

    let _ = fs::remove_dir_all(&dir);
}

// --- T2 P3: 根包共用一份锁（顺序稳定、不改写、移除清理、失败不覆盖旧锁） ---

#[test]
fn t2_p3_lockfile_stability_cleanup_and_preservation_on_failure() {
    let dir = temp_dir("p3_lock");
    let root = dir.join("root");
    let dep_a = dir.join("a");
    let dep_b = dir.join("b");
    write_pack(&dep_a, "pack a @1.0.0\n");
    write_pack(&dep_b, "pack b @1.0.0\n");
    write_pack(
        &root,
        "pack root @1.0.0\ndepend b from path \"../b\"\ndepend a from path \"../a\"\n",
    );

    // 首次解析写锁，顺序稳定（按依赖名排序：a 在 b 前）
    resolve(&root, Options::default()).unwrap();
    let lock_path = root.join("x.lock");
    let lock1 = fs::read_to_string(&lock_path).unwrap();
    assert!(lock1.starts_with("x.lock 1\n"), "锁头应为 x.lock 1:\n{lock1}");
    let pos_a = lock1.find("\na\t").unwrap();
    let pos_b = lock1.find("\nb\t").unwrap();
    assert!(pos_a < pos_b, "锁行应按依赖名排序:\n{lock1}");

    // 重复解析结果完全一致
    resolve(&root, Options::default()).unwrap();
    let lock2 = fs::read_to_string(&lock_path).unwrap();
    assert_eq!(lock1, lock2);

    // 移除依赖 b 后旧行被清除
    write_pack(&root, "pack root @1.0.0\ndepend a from path \"../a\"\n");
    resolve(&root, Options::default()).unwrap();
    let lock3 = fs::read_to_string(&lock_path).unwrap();
    assert!(lock3.contains("\na\t") && !lock3.contains("\nb\t"), "移除依赖后应清除旧行:\n{lock3}");

    // 解析中途失败（引用不存在的包）不得覆盖已有锁
    write_pack(
        &root,
        "pack root @1.0.0\ndepend a from path \"../a\"\ndepend missing from path \"../missing\"\n",
    );
    assert!(resolve(&root, Options::default()).is_err());
    let lock_after_fail = fs::read_to_string(&lock_path).unwrap();
    assert_eq!(lock3, lock_after_fail, "解析失败不得覆盖已有锁");

    // 损坏的锁文件 / 错误版本被拒绝
    fs::write(&lock_path, "x.lock 999\n").unwrap();
    write_pack(&root, "pack root @1.0.0\ndepend a from path \"../a\"\n");
    assert!(
        resolve(&root, Options::default()).is_err(),
        "错误锁版本应拒绝"
    );
    assert_eq!(
        fs::read_to_string(&lock_path).unwrap(),
        "x.lock 999\n",
        "损坏锁报错时不得擅自覆写"
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- T2 P7: 工作区修改立即可见、不同根包独立锁、传递依赖不改子包锁 ---

#[test]
fn t2_p7_workspace_edits_visible_and_independent_root_locks() {
    let dir = temp_dir("p7_ws");
    let root1 = dir.join("root1");
    let root2 = dir.join("root2");
    let mid = dir.join("mid");
    let leaf = dir.join("leaf");

    write_pack(&leaf, "pack leaf @1.0.0\n");
    fs::write(leaf.join("leaf.x"), "/// 值。\npub fn val() -> I64 {\n    return 1\n}\n").unwrap();
    write_pack(&mid, "pack mid @1.0.0\ndepend leaf from path \"../leaf\"\n");
    // 先给 mid 自己生成一份锁，确认后续解析 root1 不改写 mid 的锁
    resolve(&mid, Options::default()).unwrap();
    let mid_lock_before = fs::read_to_string(mid.join("x.lock")).unwrap();

    write_pack(&root1, "pack root1 @1.0.0\ndepend mid from path \"../mid\"\n");
    write_pack(&root2, "pack root2 @1.0.0\ndepend leaf from path \"../leaf\"\n");

    resolve(&root1, Options::default()).unwrap();
    resolve(&root2, Options::default()).unwrap();

    // 不同根包各自有自己的锁，且传递依赖不改子包 mid 的锁
    assert!(root1.join("x.lock").exists());
    assert!(root2.join("x.lock").exists());
    assert_eq!(
        fs::read_to_string(mid.join("x.lock")).unwrap(),
        mid_lock_before,
        "解析根包不得改写子包的 x.lock"
    );

    // 修改工作区路径依赖源码后，x_sema 立即看到新源码（无需重新解析/不被锁冻结）
    fs::write(
        root2.join("main.x"),
        "use leaf\nfn run() -> I64 {\n    return leaf.val()\n}\n",
    )
    .unwrap();
    let r_ok = x_sema::check_paths(&[root2.to_str().unwrap()]).unwrap();
    assert!(r_ok.diags.is_empty(), "{:?}", r_ok.diags);

    // 改坏 leaf.x 的返回类型 -> root2 立即看到变更并报类型错
    fs::write(leaf.join("leaf.x"), "/// 值。\npub fn val() -> String {\n    return \"hi\"\n}\n").unwrap();
    let r_changed = x_sema::check_paths(&[root2.to_str().unwrap()]).unwrap();
    assert!(
        r_changed.diags.iter().any(|d| d.diag.code == "X0320"),
        "工作区路径依赖修改应立即可见: {:?}",
        r_changed.diags
    );

    let _ = fs::remove_dir_all(&dir);
}
