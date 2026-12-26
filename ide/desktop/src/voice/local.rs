//! Bind the trusted X capture plan to the installed offline provider.
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};
use x_runtime::{ProcessRecognizer, Recognizer};

pub struct Local(PathBuf);

impl Local {
    pub fn open(bin: &Path, engine: &str, seconds: u64) -> Result<Self, String> {
        if engine != "dictate" || !(1..=300).contains(&seconds) {
            return Err("本机听写配置无效。".into());
        }
        let path = bin.join("x-dictate.exe");
        if !path.is_file() {
            return Err("缺少本机听写组件 x-dictate.exe，请修复安装。".into());
        }
        Ok(Self(path))
    }

    pub fn recognize(&self, wav: Vec<u8>, cancel: &Receiver<bool>) -> Result<String, String> {
        // x_mic supplies canonical mono 16 kHz PCM. Keep a whole utterance together.
        let pcm = wav
            .get(44..)
            .filter(|p| !p.is_empty() && p.len() % 2 == 0 && p.len() <= 9_600_000)
            .ok_or("本机录音长度无效。")?;
        let samples: Vec<_> = pcm
            .chunks_exact(2)
            .map(|v| i16::from_le_bytes([v[0], v[1]]))
            .collect();
        drop(wav);
        let stopped = || loop {
            match cancel.try_recv() {
                Ok(true) => continue,
                Err(TryRecvError::Empty) => return false,
                _ => return true,
            }
        };
        let limit = Duration::from_secs(25 + samples.len() as u64 / 8000);
        ProcessRecognizer::open(&self.0, limit)?
            .recognize(16000, &samples, &stopped)
            .map_err(|e| match e.kind() {
                ErrorKind::Interrupted => "听写已取消。".into(),
                ErrorKind::TimedOut => "本机听写超时。".into(),
                ErrorKind::InvalidData => "本机听写返回的文字无效。".into(),
                _ => format!("本机听写失败，请检查系统语音识别组件。{e}"),
            })
    }
}
