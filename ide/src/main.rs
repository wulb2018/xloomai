//! IDE 的窗口程序。界面在主线程，做事的都在另一个线程里，窗口不会卡住。
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use xide::agent::{serve, Talk};

    let mut worker = None;
    xide::win::run(|window| {
        let (to, hear) = tokio::sync::mpsc::unbounded_channel();
        worker = Some(std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("系统能创建线程和定时器");
            runtime.block_on(serve(Talk::new(move |event| window.send(event), hear)));
        }));
        Box::new(move |command| {
            let _ = to.send(command);
        })
    });
    // 窗口关了，等应用收拾完再退出。
    if let Some(worker) = worker {
        let _ = worker.join();
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("界面目前只有 Windows 版");
}
