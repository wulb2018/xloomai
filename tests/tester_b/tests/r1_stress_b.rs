//! R1 B6：发布版压测的正确性底线。完整十万轮由 `xrt-stress` 在 release 下跑。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::path::PathBuf;
use x_runtime::{Event, Runtime, State};

fn image(name: &str) -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop();
    dir.pop();
    let p = dir
        .join("target")
        .join("r1-regression")
        .join("target")
        .join("debug")
        .join(name);
    assert!(
        p.exists(),
        "缺少参考镜像 {}，请先运行 .\\runtime\\rebuild-r1.ps1",
        p.display()
    );
    p
}

fn cycle(rt: &Runtime) {
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    let b = rt.weave(&image("bumper.xs")).unwrap();
    assert_eq!(rt.state(c), Some(State::Active));
    assert_eq!(rt.state(b), Some(State::Active));
    assert_eq!(rt.call_tool("bump", 1), Some(1001));
    rt.unweave(c);
    rt.unweave(b);
    let ev = rt.events();
    let unmapped = ev
        .iter()
        .filter(|e| matches!(e, Event::Removed { unmapped: Some(true), .. }))
        .count();
    assert_eq!(unmapped, 2, "{ev:?}");
    assert_eq!(rt.strand_count(), 0);
    assert!(rt.tools().is_empty());
    assert_eq!(rt.live_region_bytes(), 0);
    rt.clear_events();
}

#[test]
fn r1_b6_repeated_weave_unweave_leaves_no_residue() {
    let rt = Runtime::new().unwrap();
    for _ in 0..200 {
        cycle(&rt);
    }
}
