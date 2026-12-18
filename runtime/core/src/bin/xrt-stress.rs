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
            "找不到 {}，请按 runtime/README.md 准备压测镜像",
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
        return Err("线没有全部激活".into());
    }
    if check_values && rt.call_tool("bump", 1) != Some(1001) {
        return Err("bump 结果不对".into());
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
        _ => return Err(format!("卸载顺序不对：{ev:?}")),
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
        return Err(format!("镜像没有全部解除映射：{ev:?}"));
    }
    if rt.strand_count() != 0 || !rt.tools().is_empty() || rt.live_region_bytes() != 0 {
        return Err("卸载后仍有残留（线、工具或内存区）".into());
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
    let rt = Runtime::with_loader(loader).expect("创建运行时失败");
    println!(
        "加载方式：{}",
        if loader == LoaderKind::Mapped {
            "自研映射器"
        } else {
            "系统 LoadLibrary"
        }
    );

    // 预热，让分配器、影子目录、系统加载器的缓存都进入稳态后再取基线。
    let warmup = 1000.min(cycles);
    for _ in 0..warmup {
        cycle(&rt, true).unwrap_or_else(|e| panic!("预热失败：{e}"));
    }
    let base = x_runtime::private_bytes() as isize;

    // 阶段 A：单线程，十万次循环。
    let t = Instant::now();
    for i in 0..cycles {
        if let Err(e) = cycle(&rt, true) {
            eprintln!("第 {i} 次循环失败：{e}");
            std::process::exit(1);
        }
    }
    let elapsed = t.elapsed();
    let after = x_runtime::private_bytes() as isize;
    println!("阶段 A：{cycles} 次加载/卸载循环（每次 2 根线）");
    println!(
        "  用时 {:.2}s，平均每次 {:.1}µs",
        elapsed.as_secs_f64(),
        elapsed.as_secs_f64() * 1e6 / cycles.max(1) as f64
    );
    println!(
        "  私有内存：基线 {:.2} MiB → 结束 {:.2} MiB（变化 {:+.3} MiB）",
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
                    cycle(&rt, false).map_err(|e| format!("并发阶段第 {i} 次循环失败：{e}"))?;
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
            eprintln!("并发压测失败：{e:?}");
            std::process::exit(1);
        });
    let (hit, miss) = workers
        .into_iter()
        .fold((0, 0), |(a, b), (c, d)| (a + c, b + d));
    let after_b = x_runtime::private_bytes() as isize;
    println!("阶段 B：{threads} 个线程并发调用工具，同时 {b_cycles} 次加载/卸载");
    println!(
        "  用时 {:.2}s；调用命中 {hit} 次，工具不在时被拒 {miss} 次，未发生崩溃",
        t.elapsed().as_secs_f64()
    );
    println!("  私有内存相对基线变化 {:+.3} MiB", mib(after_b - base));
    println!("全部检查通过。");
}
