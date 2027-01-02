//! Bind the trusted X capture plan to the installed offline provider.
use std::{
    cell::RefCell,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};
use x_runtime::{ProcessRecognizer, Recognizer};

pub struct Local(PathBuf);

impl Local {
    pub fn open(bin: &Path, engine: &str) -> Result<Self, String> {
        if engine != "dictate" {
            return Err(x_ide_text::t!("本机听写配置无效。").into());
        }
        let path = bin.join("x-dictate.exe");
        if !path.is_file() {
            return Err(x_ide_text::t!("缺少本机听写组件 x-dictate.exe，请修复安装。").into());
        }
        Ok(Self(path))
    }

    pub fn recognize(
        &self,
        samples: &[i16],
        cancel: tokio::sync::oneshot::Receiver<()>,
        limit: Duration,
    ) -> Result<String, String> {
        let cancel = RefCell::new(cancel);
        let stopped = || {
            !matches!(
                cancel.borrow_mut().try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            )
        };
        ProcessRecognizer::open(&self.0, limit)?
            .recognize(16000, samples, &stopped)
            .map_err(|e| match e.kind() {
                ErrorKind::Interrupted => x_ide_text::t!("听写已取消。").into(),
                ErrorKind::TimedOut => x_ide_text::t!("本机听写超时。").into(),
                ErrorKind::InvalidData => x_ide_text::t!("本机听写返回的文字无效。").into(),
                _ => x_ide_text::t!("本机听写失败，请检查系统语音识别组件。{1}", e),
            })
    }
}
