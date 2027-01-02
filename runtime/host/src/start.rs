//! `xhost --start`：命令行程序（spec/run.md 第 3 节）。标准输入输出归程序，宿主的话只写标准错误。
//! 程序在自己的线程上运行，主线程推进编排、看有没有按 Ctrl-C，最后拆出全部的线。
use crate::control::{log, PATIENCE, STOP, TICK, WAIT};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use x_agent::program::{self, Exit};
use x_runtime::{Event, Health, Runtime, Stdio, StrandId};

pub enum Woven {
    File(PathBuf),
    Inside {
        at: PathBuf,
        image: Vec<u8>,
        tools: Option<Vec<u8>>,
    },
}

pub struct Options {
    pub images: Vec<Woven>,
    /// 第几个镜像，从 0 起。
    pub slot: usize,
    pub tool: String,
    pub args: Vec<String>,
    pub wait: Option<Duration>,
    /// `--listen` 的覆盖项。
    pub bind: BTreeMap<String, String>,
}

/// 程序是怎么停下来的。
enum End {
    Returned(Exit),
    /// 断线、启动不了。
    Broken(String),
    /// 读标准输出的一方走了。
    Unread,
    /// 收到了要停下的信号，值是退出码。
    Interrupted(u8),
}

pub fn run(mut rt: Runtime, stdio: &Arc<Stdio>, mut options: Options) -> Result<ExitCode, String> {
    stop::watch(stdio.clone())?;
    rt.set_weave_patience(PATIENCE);
    // 没有人可以问。
    rt.approve_with(|approval| {
        crate::say(format_args!(
            "{} asked for more permissions to replace or insert strands; refused, because there is nobody to ask while a program runs",
            approval.upgrade().name
        ));
        approval.reject();
    });
    let rt = Arc::new(rt);
    let mut host = Host {
        rt: &rt,
        stdio,
        bind: &options.bind,
        faults: vec![],
        broke: vec![],
    };
    let mut call = None;
    let images = std::mem::take(&mut options.images);
    let end = host.program(&options, images, &mut call);
    // 拆出时撤回改动也可能停不下来。
    let (done, unfinished) = mpsc::channel::<()>();
    let (host_rt, host_io) = (rt.clone(), stdio.clone());
    thread::spawn(move || {
        if unfinished.recv_timeout(STOP) == Err(mpsc::RecvTimeoutError::Timeout) {
            // 停不下来的那次调用不算，它以前的都存好。
            let _ = host_rt.flush();
            eprintln!("{}: it did not stop within {STOP:?} and was ended by force; an undo may be in an endless loop", crate::name());
            host_io.restore();
            std::process::exit(stop::code().unwrap_or(1).into());
        }
    });
    rt.unweave_all();
    if let Some(call) = call {
        let _ = call.join();
    }
    let saved = rt.flush();
    host.events();
    drop(done);
    // 对方读得慢时一直等，直到读完或者再按一次 Ctrl-C。已经按过的不再久等。
    let until = Instant::now() + Duration::from_secs(1);
    let wrote = stdio.finish(|| stop::code().is_some() && Instant::now() >= until);
    let code = match end {
        Ok(End::Returned(Exit::Code(n))) => u8::try_from(n).unwrap_or_else(|_| {
            eprintln!(
                "{}: the program returned {n}; an exit code must be from 0 to 255, so it is 255",
                crate::name()
            );
            255
        }),
        Ok(End::Returned(Exit::Failed(why))) => {
            eprintln!("{why}");
            1
        }
        Ok(End::Unread) => 0,
        Ok(End::Interrupted(code)) => code,
        Ok(End::Broken(why)) => {
            // 断线的原因在事件里已经说过了。
            if !host
                .faults
                .iter()
                .any(|f| f.contains(&why) || why.contains(f.as_str()))
            {
                eprintln!("{}: {why}", crate::name());
            }
            1
        }
        Err(why) => {
            eprintln!("{}: {why}", crate::name());
            1
        }
    };
    stdio.restore();
    wrote.and(saved)?;
    Ok(code.into())
}

struct Host<'a> {
    rt: &'a Arc<Runtime>,
    stdio: &'a Stdio,
    bind: &'a BTreeMap<String, String>,
    /// 已经写出来的断线原因。
    faults: Vec<String>,
    /// 断过的线。
    broke: Vec<String>,
}

impl Host<'_> {
    /// 织入、等激活、运行，到该停下为止。
    fn program(
        &mut self,
        options: &Options,
        images: Vec<Woven>,
        call: &mut Option<thread::JoinHandle<()>>,
    ) -> Result<End, String> {
        let rt = self.rt;
        let mut ids = vec![];
        for image in images {
            ids.push(match image {
                Woven::File(path) => rt.weave(&path)?,
                Woven::Inside { at, image, tools } => {
                    rt.weave_bytes(&at, &image, tools.as_deref())?
                }
            });
            if let Some(code) = stop::code() {
                return Ok(End::Interrupted(code));
            }
        }
        rt.weave_inserted();
        for (strand, why) in rt.unused_allowed(true) {
            crate::say(format_args!("{strand}: {why}"));
        }
        let id = ids[options.slot];
        let name = rt.strand_name(id).unwrap_or_default();
        let busy = |id: &StrandId| rt.health(*id) == Some(Health::Busy);
        let end = Instant::now() + options.wait.unwrap_or(WAIT);
        while !rt.run_until(TICK, |_| stop::code().is_some() || !ids.iter().any(busy)) {
            self.events();
            if Instant::now() >= end {
                break;
            }
        }
        if let Some(code) = stop::code() {
            return Ok(End::Interrupted(code));
        }
        self.events();
        self.listen();
        match rt.health(id) {
            Some(Health::Active) => {}
            Some(Health::Down(why)) => {
                let hint = crate::hints(rt, rt.current(id).unwrap_or(id), true);
                return Ok(End::Broken(format!("{name}: {why}{hint}")));
            }
            _ => return Err(format!("timed out before {name} was ready")),
        }

        let (send, result) = mpsc::channel();
        let (run, tool, args) = (rt.clone(), options.tool.clone(), options.args.clone());
        let work = move || {
            let now = run.current(id).unwrap_or(id);
            let _ = send.send(program::start(&run, now, &tool, &args));
            run.nudge();
        };
        let thread = thread::Builder::new()
            .name("x-program".into())
            .spawn(work)
            .map_err(|e| format!("the host cannot start a new thread: {e}"))?;
        *call = Some(thread);
        loop {
            let ended = RefCell::new(None);
            rt.run_until(TICK, |_| {
                *ended.borrow_mut() = match result.try_recv() {
                    Ok(end) => Some(end),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(_) => Some(Err("the thread of the program is gone".into())),
                };
                ended.borrow().is_some() || stop::code().is_some() || self.stdio.closed()
            });
            if self.events() {
                self.listen();
            }
            if let Some(end) = ended.into_inner() {
                return Ok(end.map_or_else(End::Broken, End::Returned));
            }
            if let Some(code) = stop::code() {
                return Ok(End::Interrupted(code));
            }
            if self.stdio.closed() {
                return Ok(End::Unread);
            }
        }
    }

    /// 日志和故障写到标准错误。返回线有没有变化。
    fn events(&mut self) -> bool {
        let mut changed = false;
        for event in self.rt.take_events() {
            match &event {
                Event::Activated { .. } | Event::Committed { .. } => changed = true,
                Event::Fault { name, detail, .. } => {
                    self.broke.push(name.clone());
                    // 同一个原因可能从几次调用里各来一次。
                    if self.faults.contains(detail) {
                        continue;
                    }
                    self.faults.push(detail.clone());
                }
                // 断线以后还有这一条，原因已经写过了。
                Event::Failed { name, .. } if self.broke.contains(name) => continue,
                _ => {}
            }
            log(&event);
        }
        changed
    }

    /// 打开线声明的监听地址，已经打开的不动。
    fn listen(&self) {
        for tried in self.rt.listen(self.bind) {
            match tried.address {
                Ok(address) => {
                    crate::say(format_args!("{} is listening on {address}", tried.strand))
                }
                Err(e) => crate::say(format_args!("{}: {e}", tried.strand)),
            }
        }
    }
}

/// 第一次按 Ctrl-C 只记下来，由主线程拆出；第二次马上退出。
mod stop {
    use std::sync::atomic::{AtomicU8, Ordering::SeqCst};

    static CODE: AtomicU8 = AtomicU8::new(0);

    /// 要停下时的退出码。
    pub fn code() -> Option<u8> {
        Some(CODE.load(SeqCst)).filter(|c| *c != 0)
    }

    #[cfg(windows)]
    pub fn watch(stdio: std::sync::Arc<x_runtime::Stdio>) -> Result<(), String> {
        use std::sync::OnceLock;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetConsoleCtrlHandler(
                handler: Option<unsafe extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }
        static STDIO: OnceLock<std::sync::Arc<x_runtime::Stdio>> = OnceLock::new();
        /// 系统为每次按键另开一个线程来调用。
        unsafe extern "system" fn pressed(kind: u32) -> i32 {
            let again = CODE.swap(130, SeqCst) != 0;
            // 关窗口、注销、关机：一返回进程就没了，等主线程收拾完自己退出。
            if kind > 1 {
                std::thread::sleep(super::STOP * 2);
            } else if again {
                if let Some(stdio) = STDIO.get() {
                    stdio.restore()
                }
                std::process::exit(130)
            }
            1
        }
        let _ = STDIO.set(stdio);
        // SAFETY: 函数一直有效，只碰原子量和同步的句柄。
        if unsafe { SetConsoleCtrlHandler(Some(pressed), 1) } == 0 {
            return Err(format!(
                "cannot watch for Ctrl-C: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    #[cfg(unix)]
    pub fn watch(_: std::sync::Arc<x_runtime::Stdio>) -> Result<(), String> {
        extern "C" fn came(signal: i32) {
            let code = 128 + signal as u8;
            if CODE.swap(code, SeqCst) != 0 {
                // SAFETY: _exit 可以在信号处理里用。
                unsafe { libc::_exit(code.into()) }
            }
        }
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            // SAFETY: 处理函数只用原子量和 _exit。启动者让忽略的信号仍然忽略。
            let set = unsafe {
                let mut old: libc::sigaction = std::mem::zeroed();
                if libc::sigaction(signal, std::ptr::null(), &mut old) == 0
                    && old.sa_sigaction == libc::SIG_IGN
                {
                    continue;
                }
                let mut new: libc::sigaction = std::mem::zeroed();
                new.sa_sigaction = came as extern "C" fn(i32) as usize;
                new.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut new.sa_mask);
                libc::sigaction(signal, &new, std::ptr::null_mut())
            };
            if set != 0 {
                return Err(format!(
                    "cannot watch for Ctrl-C: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
        Ok(())
    }
}
