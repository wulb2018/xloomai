//! IDE 和每个做出来的应用都是这一个程序。尾部附着应用的就是应用，没有附着的是 IDE。
//!
//! 界面在主线程，做事的都在另一个线程里，窗口不会卡住。
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use std::io::Write;

    use xide::{
        agent::{serve, Talk},
        payload,
        ui::Event,
        win,
    };

    let package = payload::mine();
    // IDE 交付时这样打开应用：旧的一份先关掉，打开以后说一声，再把交付时要说的话给用户看。
    let handed_over = std::env::args().nth(1).is_some_and(|a| a == "--take-over");
    if let Some(p) = package {
        if !win::only_one(&p.about.name, handed_over) {
            return;
        }
    }
    let exe = std::env::current_exe().unwrap_or_default();
    payload::clean(&exe);
    let mut worker = None;
    let app = package.map(|p| (p.about.name.as_str(), &p.about.look));
    win::run(app, |window, pages, calls| {
        let (to, hear) = tokio::sync::mpsc::unbounded_channel();
        worker = Some(std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("系统能创建线程和定时器");
            let show = window.clone();
            let opened = move |done: Result<(), String>| {
                if handed_over {
                    let line = match done {
                        Ok(()) => "ready".to_string(),
                        Err(why) => format!("没有启动起来：{}", why.replace('\n', " ")),
                    };
                    let _ = writeln!(std::io::stdout(), "{line}");
                    show.send(Event::Show);
                }
            };
            let talk = Talk::new(move |event| window.send(event), hear);
            let app = package.map(|p| (p, exe.as_path()));
            runtime.block_on(serve(talk, pages, calls, app, opened));
        }));
        Box::new(move |command| {
            let _ = to.send(command);
        })
    });
    // 窗口关了，等应用存好数据再退出。
    if let Some(worker) = worker {
        let _ = worker.join();
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("界面目前只有 Windows 版");
}
