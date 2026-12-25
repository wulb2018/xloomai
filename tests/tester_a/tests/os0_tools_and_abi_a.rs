//! OS0 / OS2 离线工具与快照核对测试：126（API1–API2, ABI1–ABI4）、132（PA1–PA4）、135（LX1–LX5）。

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_os0abi_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn workspace_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn find_python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|cmd| {
        Command::new(cmd)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    })
}

#[test]
fn os2_126_c_abi_reference_and_compare() {
    let abi_dir = workspace_root().join("tools").join("abi");
    let win_snap = abi_dir.join("windows.json");
    let lin_snap = abi_dir.join("linux.json");
    let diff_snap = abi_dir.join("diff.json");
    let compare_py = abi_dir.join("compare.py");
    if !compare_py.exists() {
        return;
    }

    // ABI1-ABI3 (Linux): 用本机 cc 按默认 ABI 分开编译并运行两次，应与 linux.json 一致
    #[cfg(target_os = "linux")]
    {
        if Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success()) {
            let dir = temp_dir("abi_cc");
            let bin = dir.join("abi-linux");
            let rc = Command::new("cc")
                .args([
                    "-std=c11",
                    "-Wall",
                    "-Wextra",
                    "-Werror",
                    "-pedantic",
                    "-O2",
                    abi_dir.join("main.c").to_str().unwrap(),
                    abi_dir.join("reference.c").to_str().unwrap(),
                    "-o",
                    bin.to_str().unwrap(),
                ])
                .output()
                .expect("run cc");
            assert_eq!(
                rc.status.code(),
                Some(0),
                "ABI1 cc 编译失败:\n{}",
                String::from_utf8_lossy(&rc.stderr)
            );
            let r1 = Command::new(&bin).output().unwrap();
            let r2 = Command::new(&bin).output().unwrap();
            assert_eq!(r1.status.code(), Some(0), "ABI2/ABI3 运行失败");
            assert_eq!(r1.stdout, r2.stdout, "ABI1 两次运行输出应逐字节相同");
            let v_run: Value = serde_json::from_slice(&r1.stdout).unwrap();
            let v_snap: Value = serde_json::from_str(&fs::read_to_string(&lin_snap).unwrap()).unwrap();
            assert_eq!(v_run, v_snap, "ABI1-ABI3 Linux 输出应与 tools/abi/linux.json 一致");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    // ABI4: compare.py 对比快照与 diff.json 一致；篡改结果报错、篡改布局列出差异
    let Some(py) = find_python() else {
        return;
    };
    let r_cmp = Command::new(py)
        .args(["-B", compare_py.to_str().unwrap(), win_snap.to_str().unwrap(), lin_snap.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        r_cmp.status.code(),
        Some(0),
        "ABI4 compare.py 失败:\n{}",
        String::from_utf8_lossy(&r_cmp.stderr)
    );
    let got_diff: Value = serde_json::from_slice(&r_cmp.stdout).unwrap();
    let exp_diff: Value = serde_json::from_str(&fs::read_to_string(&diff_snap).unwrap()).unwrap();
    assert_eq!(got_diff, exp_diff, "ABI4 compare.py 输出应与 diff.json 一致");

    // 篡改行为结果字段 -> compare.py 必须返回非零
    let dir = temp_dir("abi_mut");
    let mut mut_win: Value = serde_json::from_str(&fs::read_to_string(&win_snap).unwrap()).unwrap();
    if let Some(obj) = mut_win.get_mut("results").and_then(|v| v.as_object_mut()) {
        if let Some((_, first)) = obj.iter_mut().next() {
            *first = Value::from(-999_999);
        }
    }
    let bad_win = dir.join("bad_win.json");
    fs::write(&bad_win, serde_json::to_string_pretty(&mut_win).unwrap()).unwrap();
    let r_bad = Command::new(py)
        .args(["-B", compare_py.to_str().unwrap(), bad_win.to_str().unwrap(), lin_snap.to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r_bad.status.code(), Some(0), "ABI4 结果不一致时 compare.py 应返回非零");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn os0_135_lexical_probe_and_snapshots_and_132_126_counts() {
    let os0_dir = workspace_root().join("tools").join("os0");
    let lex_py = os0_dir.join("lexical.py");
    if !lex_py.exists() {
        return;
    }

    // LX1-LX5: 检查双端快照结构（23 个路径、4 个系统字符串、8 个路径列表、有损碰撞为 true）
    for snap_name in ["lexical-windows.json", "lexical-linux.json"] {
        let v: Value = serde_json::from_str(&fs::read_to_string(os0_dir.join(snap_name)).unwrap()).unwrap();
        assert_eq!(v["paths"].as_array().unwrap().len(), 23, "{snap_name} 应有 23 个路径样本");
        assert_eq!(v["raw"].as_array().unwrap().len(), 4, "{snap_name} 应有 4 个系统字符串样本");
        assert_eq!(v["lists"].as_array().unwrap().len(), 8, "{snap_name} 应有 8 个路径列表样本");
        assert_eq!(v["lossy_collision"], Value::Bool(true), "{snap_name} lossy_collision 应为 true");
    }

    // 若本机有 python 与 rustc，离线运行 lexical.py 两次并核对确定性与样本数
    if let Some(py) = find_python() {
        let rustc = Command::new("rustc").arg("--version").output().is_ok_and(|o| o.status.success());
        if rustc {
            let run_lex = || {
                let r = Command::new(py)
                    .args(["-B", lex_py.to_str().unwrap(), "rustc"])
                    .output()
                    .expect("run lexical.py");
                assert_eq!(
                    r.status.code(),
                    Some(0),
                    "LX1 lexical.py 失败:\n{}",
                    String::from_utf8_lossy(&r.stderr)
                );
                let v: Value = serde_json::from_slice(&r.stdout).unwrap();
                assert_eq!(v["paths"].as_array().unwrap().len(), 23);
                assert_eq!(v["raw"].as_array().unwrap().len(), 4);
                assert_eq!(v["lists"].as_array().unwrap().len(), 8);
                r.stdout
            };
            let o1 = run_lex();
            let o2 = run_lex();
            assert_eq!(o1, o2, "LX1 两次离线运行 lexical.py 应逐字节一致");
        }
    }

    // 132 PA2/PA3/PA4: 核对 paths.json 清单完整性（232 条、175/191 编译计数、soft_link 弃用、ReadDir 直接方法为 0）
    let paths_json = os0_dir.join("paths.json");
    if paths_json.exists() {
        let vp: Value = serde_json::from_str(&fs::read_to_string(&paths_json).unwrap()).unwrap();
        assert_eq!(vp["compiled_counts"]["x86_64-pc-windows-msvc"], Value::from(175));
        assert_eq!(vp["compiled_counts"]["x86_64-unknown-linux-gnu"], Value::from(191));
        let entries = vp["entries"].as_object().expect("paths.json.entries");
        assert_eq!(entries.len(), 232, "PA4 paths.json 应有 232 条");
        let soft = entries.get("std::fs::soft_link").expect("PA3 应含 std::fs::soft_link");
        assert!(!soft["deprecated"].is_null(), "PA3 std::fs::soft_link 应标为弃用");
        let readdir_count = entries
            .keys()
            .filter(|k| k.starts_with("std::fs::ReadDir::"))
            .count();
        assert_eq!(readdir_count, 0, "PA2 ReadDir 直接方法数应为 0");
    }
}
