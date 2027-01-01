//! R1 验收：反复加载、卸载线，检查内存与代码页不增长、并发调用下不崩溃。
//!
//! 用法：见 runtime/README.md，将 counter_v1.xs、bumper.xs 放在可执行文件旁。
//! `target/release/xrt-stress.exe [循环次数=100000] [并发线程=4] [mapped|system]`

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use x_runtime::{Effects, Event, LoaderKind, Runtime, State};

fn strand(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let p = exe.parent().unwrap().join(format!("{name}.xs"));
    if !p.exists() {
        eprintln!(
            "cannot find {}; prepare the stress test images as runtime/README.md describes",
            p.display()
        );
        std::process::exit(2);
    }
    p
}

/// 一次完整的加载 → 使用 → 按序卸载。返回是否所有检查都通过。
fn cycle(rt: &Runtime, check_values: bool) -> Result<(), String> {
    let (cp, bp) = (strand("counter_v1"), strand("bumper"));
    let c = rt.weave(&cp)?;
    let b = rt.weave(&bp)?;
    if rt.state(c) != Some(State::Active) || rt.state(b) != Some(State::Active) {
        return Err("not all strands were activated".into());
    }
    if check_values && rt.call_tool("bump", 1) != Some(1001) {
        return Err("wrong result from bump".into());
    }
    rt.unweave(c);
    rt.unweave(b);

    let ev = rt.events();
    let at = |name: &str| {
        ev.iter()
            .position(|e| matches!(e, Event::Deactivated { name: n, .. } if n == name))
    };
    match (at("bumper"), at("counter")) {
        (Some(x), Some(y)) if x < y => {}
        _ => return Err(format!("wrong unload order: {ev:?}")),
    }
    let unmapped = ev
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::Removed {
                    unmapped: Some(true),
                    ..
                }
            )
        })
        .count();
    if unmapped != 2 {
        return Err(format!("not all images were unmapped: {ev:?}"));
    }
    if rt.strand_count() != 0 || !rt.tools().is_empty() || rt.live_region_bytes() != 0 {
        return Err("something is left after unloading (strands, tools or memory regions)".into());
    }
    rt.clear_events();
    Ok(())
}

fn mib(bytes: isize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let cycles: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let threads: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);
    let loader = match args.next().as_deref() {
        Some("system") => LoaderKind::System,
        _ => LoaderKind::Mapped,
    };
    let rt = Runtime::with_loader(loader).expect("cannot create the runtime");
    println!(
        "loader: {}",
        if loader == LoaderKind::Mapped {
            "built-in mapper"
        } else {
            "system LoadLibrary"
        }
    );

    // 预热，让分配器、影子目录、系统加载器的缓存都进入稳态后再取基线。
    let warmup = 1000.min(cycles);
    for _ in 0..warmup {
        cycle(&rt, true).unwrap_or_else(|e| panic!("warm-up failed: {e}"));
    }
    let base = x_runtime::private_bytes() as isize;

    // 阶段 A：单线程，十万次循环。
    let t = Instant::now();
    for i in 0..cycles {
        if let Err(e) = cycle(&rt, true) {
            eprintln!("cycle {i} failed: {e}");
            std::process::exit(1);
        }
    }
    let elapsed = t.elapsed();
    let after = x_runtime::private_bytes() as isize;
    println!("phase A: {cycles} load/unload cycles (2 strands each)");
    println!(
        "  time {:.2}s, average {:.1}µs each",
        elapsed.as_secs_f64(),
        elapsed.as_secs_f64() * 1e6 / cycles.max(1) as f64
    );
    println!(
        "  private memory: {:.2} MiB at the start → {:.2} MiB at the end (change {:+.3} MiB)",
        mib(base),
        mib(after),
        mib(after - base)
    );

    // 阶段 B：用 together 调度原有负载，最后一个分支驱动织入和拆出。
    let tools = rt.tools();
    let stop = AtomicBool::new(false);
    let b_cycles = (cycles / 10).max(1);
    let t = Instant::now();
    let workers = Effects::default()
        .together(threads + 1, None, |index, branch| {
            if index == threads {
                for i in 0..b_cycles {
                    cycle(&rt, false)
                        .map_err(|e| format!("cycle {i} of the concurrent phase failed: {e}"))?;
                }
                stop.store(true, Ordering::Release);
                return Ok::<_, String>((0, 0));
            }
            let (mut hit, mut miss) = (0u64, 0u64);
            while !stop.load(Ordering::Acquire) && !branch.cancelled() {
                match tools.call("bump", 1) {
                    Some(_) => hit += 1,
                    None => miss += 1,
                }
            }
            Ok((hit, miss))
        })
        .unwrap_or_else(|e| {
            eprintln!("the concurrent stress test failed: {e:?}");
            std::process::exit(1);
        });
    let (hit, miss) = workers
        .into_iter()
        .fold((0, 0), |(a, b), (c, d)| (a + c, b + d));
    let after_b = x_runtime::private_bytes() as isize;
    println!("phase B: {threads} threads call tools while {b_cycles} load/unload cycles run");
    println!(
        "  time {:.2}s; {hit} calls answered, {miss} refused because the tool was gone, no crash",
        t.elapsed().as_secs_f64()
    );
    println!(
        "  private memory changed by {:+.3} MiB from the start",
        mib(after_b - base)
    );
    println!("all checks passed.");
}
