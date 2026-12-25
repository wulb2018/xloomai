//! 启动别的程序，随时能从别的线程结束它。
use crate::os;
use std::io;
use std::process::{Child, Command, ExitStatus};
use std::sync::Mutex;

/// 取消和超时都落到这里：结束这个程序和它启动的全部程序。
#[derive(Default)]
pub(crate) struct Stop(Mutex<State>);
#[derive(Default)]
struct State {
    stopped: bool,
    tree: Option<os::Tree>,
}

pub(crate) enum StartError {
    Spawn(io::Error),
    /// 系统已创建子进程。保留原来清理时的等待结果。
    Adopt(io::Error, io::Result<ExitStatus>),
}

impl Stop {
    pub(crate) fn now(&self) {
        self.stop_running();
    }
    /// 本次请求是否首次要求停止仍在管理的进程。
    pub(crate) fn stop_running(&self) -> bool {
        let mut state = self.0.lock().unwrap();
        let first = !state.stopped && state.tree.is_some();
        state.stopped = true;
        if let Some(tree) = &state.tree {
            tree.kill();
        }
        first
    }
    pub(crate) fn stopped(&self) -> bool {
        self.0.lock().unwrap().stopped
    }
    /// 已经取消时不启动，返回空。
    pub(crate) fn start(&self, cmd: &mut Command) -> io::Result<Option<Child>> {
        self.start_detailed(cmd).map_err(|e| match e {
            StartError::Spawn(e) | StartError::Adopt(e, _) => e,
        })
    }
    pub(crate) fn start_detailed(&self, cmd: &mut Command) -> Result<Option<Child>, StartError> {
        let mut state = self.0.lock().unwrap();
        if state.stopped {
            return Ok(None);
        }
        os::Tree::prepare(cmd);
        let mut child = cmd.spawn().map_err(StartError::Spawn)?;
        match os::Tree::adopt(&child) {
            Ok(tree) => state.tree = Some(tree),
            Err(e) => {
                let _ = child.kill();
                return Err(StartError::Adopt(e, child.wait()));
            }
        }
        Ok(Some(child))
    }
    /// 结束了没有。结束时把它留下的子进程也收拾掉。
    pub(crate) fn settle(&self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        let mut state = self.0.lock().unwrap();
        let Some(tree) = &state.tree else {
            return child.try_wait();
        };
        let status = tree.settle(child)?;
        if status.is_some() {
            state.tree = None;
        }
        Ok(status)
    }
}
