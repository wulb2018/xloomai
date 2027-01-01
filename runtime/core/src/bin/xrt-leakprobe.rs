//! 对比两种加载方式在反复加载/卸载下的内存增长。
//!
//! `target/release/xrt-leakprobe.exe [每组次数=20000]`
//!   系统-裸    只 LoadLibrary / FreeLibrary 同一份线镜像
//!   映射-裸    只用自研映射器映射 / 卸载同一份线镜像（镜像字节已在内存里）
//!   系统-完整  运行时（系统加载器）跑提供方 + 消费方的完整循环
//!   映射-完整  运行时（自研映射器）跑同样的完整循环
//!
//! 系统加载器只有 Windows 上有，其他系统只测映射器的两项。
//!
//! 使用 `xrt-leakprobe.exe sys <可信 DLL 路径> [次数]` 只跑 LoadLibrary 循环。

use std::path::PathBuf;
use x_runtime::loader::{Library, ShadowDir};
use x_runtime::mapper::MappedImage;
use x_runtime::{LoaderKind, Runtime};

fn strand(name: &str) -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join(format!("{name}.xs"))
}

fn measure(label: &str, n: usize, mut f: impl FnMut()) {
    for _ in 0..500 {
        f();
    }
    let before = x_runtime::private_bytes() as f64;
    let t = std::time::Instant::now();
    for _ in 0..n {
        f();
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
    let after = x_runtime::private_bytes() as f64;
    println!(
        "{label:<10} {n} times: private memory {:+8.3} MiB, average {:+7.1} bytes each, {us:8.1} µs each",
        (after - before) / 1048576.0,
        (after - before) / n as f64
    );
}

fn full(rt: &Runtime) {
    let c = rt.weave(&strand("counter_v1")).unwrap();
    let b = rt.weave(&strand("bumper")).unwrap();
    rt.unweave(c);
    rt.unweave(b);
    rt.clear_events();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("sys") {
        let Some(path) = args.get(2).map(PathBuf::from) else {
            eprintln!("usage: xrt-leakprobe sys <trusted DLL path> [count]");
            std::process::exit(2);
        };
        let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(20_000);
        measure("sys", n, || {
            let lib = Library::open(&path).unwrap();
            assert!(
                lib.close(),
                "the DLL is still mapped after unloading; use a DLL that no other module uses"
            );
        });
        return;
    }
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20_000);

    if cfg!(windows) {
        let shadow = ShadowDir::new().unwrap();
        let staged = shadow.stage(&strand("counter_v1")).unwrap();
        measure("sys-bare", n, || {
            let lib = Library::open(&staged).unwrap();
            assert!(lib.close());
        });
    }

    let bytes = std::fs::read(strand("counter_v1")).unwrap();
    measure("map-bare", n, || {
        let img = MappedImage::from_bytes(&bytes).unwrap();
        assert!(img.close());
    });

    if cfg!(windows) {
        let rt = Runtime::with_loader(LoaderKind::System).unwrap();
        measure("sys-full", n, || full(&rt));
    }

    let rt = Runtime::with_loader(LoaderKind::Mapped).unwrap();
    measure("map-full", n, || full(&rt));
}
