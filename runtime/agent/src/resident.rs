//! 常驻工具：线激活着就让它运行。线停下或者换掉以后，等它重新激活再启动，工具自己返回才算结束。
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

/// 线没有停下、工具却出错时，隔一会儿再启动。连续出错时间隔加倍。
const FIRST: Duration = Duration::from_millis(100);
const LONGEST: Duration = Duration::from_secs(10);
/// 隔多久看一次要不要停。
const SLICE: Duration = Duration::from_millis(100);

/// 常驻工具的经过，交给 [`Resident::start`] 的回调。
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// 工具自己返回了，不再启动。
    Returned(Value),
    /// 线停下或者换了版本，等它激活后重新启动。
    Interrupted,
    /// 工具出错，过这么久再启动。
    Failed(String, Duration),
    /// 线已经拆出，不再启动。
    Gone,
}

/// 丢弃时停止。正在执行的调用要由宿主拆出线来取消，所以先 [`Resident::stop`]，再拆出线，最后丢弃。
pub struct Resident {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Resident {
    /// `id` 可以是线用过的任何一个编号。回调在常驻工具自己的线程上执行。
    pub fn start(
        rt: Arc<Runtime>,
        id: StrandId,
        tool: String,
        json: String,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name(format!("x-keep-{tool}"))
            .spawn(move || run(&rt, id, &tool, &json, &stopped, notify))
            .map_err(|e| format!("cannot start the resident tool: {e}"))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
    /// 不再重新启动。
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release)
    }
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Resident {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    rt: &Runtime,
    id: StrandId,
    tool: &str,
    json: &str,
    stop: &AtomicBool,
    notify: impl Fn(Notice),
) {
    let stopped = || stop.load(Ordering::Acquire);
    let active = |id| rt.state(id) == Some(State::Active);
    let mut pause = FIRST;
    loop {
        let ready = |rt: &Runtime| stopped() || rt.current(id).is_none_or(active);
        while !rt.run_until(SLICE, ready) {}
        if stopped() {
            return;
        }
        let Some(now) = rt.current(id) else {
            notify(Notice::Gone);
            return;
        };
        let started = Instant::now();
        let result = Tools::bind(rt, now).and_then(|t| match t.call(tool, json, None)? {
            Response::Value(v) => Ok(v),
            Response::Draft(_) => {
                Err("a preview tool only makes drafts and cannot be resident".into())
            }
        });
        match result {
            Ok(value) => {
                notify(Notice::Returned(value));
                return;
            }
            Err(_) if stopped() => return,
            Err(_) if rt.current(id) != Some(now) || !active(now) => {
                notify(Notice::Interrupted);
                pause = FIRST;
            }
            Err(e) => {
                if started.elapsed() > LONGEST {
                    pause = FIRST
                }
                notify(Notice::Failed(e, pause));
                let end = Instant::now() + pause;
                while !stopped() && Instant::now() < end {
                    std::thread::sleep(SLICE.min(end.saturating_duration_since(Instant::now())))
                }
                pause = (pause * 2).min(LONGEST);
            }
        }
    }
}
