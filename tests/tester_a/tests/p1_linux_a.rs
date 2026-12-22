//! P1 Linux 原生运行测试（测试员 A：PL1、PL6、PL7）。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use x_runtime::{LoaderKind, Runtime, State};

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
    let p = std::env::temp_dir().join(format!("x_tester_a_p1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn p1_pl6_pl7_no_rwx_pages_and_no_mapping_leak_on_reweave() {
    let dir = temp_dir("pl6_pl7");
    let counting = workspace_root().join("runtime").join("host").join("demo").join("counting.x");
    let out = dir.join("out");
    let b = Command::new(bin_path("x"))
        .args(["build"])
        .arg(&counting)
        .args(["--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(b.status.code(), Some(0));

    let counter_xs = out.join("counting.Counter.xs");
    let dbl_xs = out.join("counting.DoubleCounter.xs");

    let rt = Runtime::with_loader(LoaderKind::Mapped).unwrap();
    let id0 = rt.weave(&counter_xs).unwrap();
    assert_eq!(rt.state(id0), Some(State::Active));

    // PL6: Linux 上映射后 /proc/self/maps 不应出现同时可写可执行的页 (rwxp)
    #[cfg(target_os = "linux")]
    {
        let maps = fs::read_to_string("/proc/self/maps").unwrap();
        let has_rwx = maps.lines().any(|l| {
            l.split_whitespace()
                .nth(1)
                .is_some_and(|perms| perms.contains('w') && perms.contains('x'))
        });
        assert!(!has_rwx, "PL6: 映射镜像后不应存在同时可写可执行的页");
    }

    rt.unweave(id0);

    // PL7: 反复织入、换线、拆出，映射条数与内存不增长
    #[cfg(target_os = "linux")]
    let maps_before = fs::read_to_string("/proc/self/maps").unwrap().lines().count();

    for _ in 0..40 {
        let id1 = rt.weave(&counter_xs).unwrap();
        let id2 = rt.reweave(id1, &dbl_xs).unwrap();
        rt.unweave(id2);
    }
    assert_eq!(rt.live_region_bytes(), 0, "PL7: 拆出后 live_region_bytes 应为 0");

    #[cfg(target_os = "linux")]
    {
        let maps_after = fs::read_to_string("/proc/self/maps").unwrap().lines().count();
        assert!(
            maps_after <= maps_before + 16,
            "PL7: 40 轮反复织入/换线/拆出后 /proc/self/maps 不应泄漏: before={maps_before}, after={maps_after}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
