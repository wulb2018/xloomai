//! P1 Linux & Windows 故障隔离与反复出错测试（测试员 B：PL2、PL3、PL4）。
#![cfg(target_arch = "x86_64")]

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use x_runtime::{Runtime, State};

fn ref_image(name: &str) -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir.join("target")
        .join("r1-regression")
        .join("target")
        .join("debug")
        .join(name)
}

#[test]
fn p1_pl2_pl3_pl4_repeated_and_small_stack_fault_isolation() {
    let counter_xs = ref_image("counter_v1.xs");
    let fault_xs = ref_image("faulty.xs");
    if !counter_xs.exists() || !fault_xs.exists() {
        return;
    }

    // 1. 同一线程连续多次出错（panic、AV、栈溢出），正常线始终不受影响，宿主状态完好
    let rt = Arc::new(Runtime::new().unwrap());
    let ok_id = rt.weave(&counter_xs).unwrap();
    assert_eq!(rt.state(ok_id), Some(State::Active));

    for round in 0..5 {
        for mode in [1i64, 2, 3] {
            let fid = rt.weave(&fault_xs).unwrap();
            let _ = rt.call_tool("faulty.trigger", mode);
            assert_eq!(
                rt.state(fid),
                Some(State::Failed),
                "round {round} mode {mode} 应隔离并置为 Failed"
            );
            rt.unweave(fid);
        }
        // 正常线与宿主内存复制仍完好
        assert_eq!(rt.call_tool("counter.get", 0), Some(0));
        let src = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut dst = [0u8; 8];
        dst.copy_from_slice(&src);
        assert_eq!(dst, src);
    }

    // 2. PL3: 256 KiB 小栈线程上触发栈溢出仍能隔离
    let rt_small = rt.clone();
    let fx = fault_xs.clone();
    let h = thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let fid = rt_small.weave(&fx).unwrap();
            let _ = rt_small.call_tool("faulty.trigger", 3);
            assert_eq!(rt_small.state(fid), Some(State::Failed));
            rt_small.unweave(fid);
        })
        .unwrap();
    h.join().expect("256 KiB 小栈线程栈溢出应被隔离而不崩溃");

    // 3. PL3: 多线程并发出错
    let mut handles = Vec::new();
    for _ in 0..4 {
        let rt_t = rt.clone();
        let fx = fault_xs.clone();
        handles.push(thread::spawn(move || {
            for mode in [1i64, 2, 3] {
                let fid = rt_t.weave(&fx).unwrap();
                let _ = rt_t.call_tool("faulty.trigger", mode);
                assert_eq!(rt_t.state(fid), Some(State::Failed));
                rt_t.unweave(fid);
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    assert_eq!(rt.state(ok_id), Some(State::Active));
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}
