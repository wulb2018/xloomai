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
impl Stop {
    pub(crate) fn now(&self) {
        let mut state = self.0.lock().unwrap();
        state.stopped = true;
        if let Some(tree) = &state.tree {
            tree.kill();
        }
    }
    pub(crate) fn stopped(&self) -> bool {
        self.0.lock().unwrap().stopped
    }
    /// 已经取消时不启动，返回空。
    pub(crate) fn start(&self, cmd: &mut Command) -> io::Result<Option<Child>> {
        let mut state = self.0.lock().unwrap();
        if state.stopped {
            return Ok(None);
        }
        os::Tree::prepare(cmd);
        let mut child = cmd.spawn()?;
        match os::Tree::adopt(&child) {
            Ok(tree) => state.tree = Some(tree),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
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
