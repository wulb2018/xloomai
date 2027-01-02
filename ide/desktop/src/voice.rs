//! The bridge supplies installation paths, session identity and cancellation.
//! The trusted X controller chooses the recognizer after capture has closed.
mod local;
use crate::{desktop::post, service::Service};
use serde_json::json;
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
    time::Duration,
};
use x_capture::{Clip, Error};

type Result<T> = std::result::Result<T, String>;

#[derive(serde::Deserialize)]
pub struct Plan {
    seconds: u64,
    engine: String,
    service: String,
}

#[derive(serde::Deserialize)]
pub struct Recognition {
    engine: String,
    service: String,
    timeout_ms: u64,
    capped: bool,
    // Bundles built before the controller specified a gain sent the original PCM.
    #[serde(default = "unity")]
    local_gain: u8,
}

fn unity() -> u8 {
    1
}

impl Plan {
    fn check(&self, bin: &Path, service: Option<&Service>) -> Result<()> {
        if !(1..=300).contains(&self.seconds) {
            return Err(x_ide_text::t!("采集时限无效。").into());
        }
        match service {
            None if self.service.is_empty() => local::Local::open(bin, &self.engine).map(|_| ()),
            Some(s)
                if self.engine.is_empty()
                    && !self.service.is_empty()
                    && self.service == s.vendor.id
                    && self.seconds == s.seconds =>
            {
                Ok(())
            }
            _ => Err(x_ide_text::t!("本轮听写配置无效。").into()),
        }
    }
}

pub struct Control {
    pub generation: String,
    plan: Plan,
    finish: Sender<()>,
    recorded: Option<Receiver<Result<Clip>>>,
    cancel: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Control {
    pub fn start(
        bin: &Path,
        plan: Plan,
        service: Option<&Service>,
        id: i64,
        generation: String,
    ) -> Result<Self> {
        plan.check(bin, service)?;
        let worker = bin.join("x-capture.exe");
        if !worker.is_file() {
            return Err(x_ide_text::t!("缺少麦克风组件 x-capture.exe，请修复安装。").into());
        }
        let seconds = plan.seconds;
        let (finish, stop) = mpsc::channel();
        let (done, recorded) = mpsc::channel();
        thread::Builder::new()
            .spawn(move || {
                let result = x_capture::record(
                    &worker,
                    seconds,
                    &stop,
                    crate::io::control_job,
                    |ms, volume| {
                        post(json!({"event":"level","token":id,"volume":volume,"ms":ms}));
                    },
                )
                .map_err(|e| {
                    match e {
                        Error::Changed => x_ide_text::t!("输入设备已断开或切换，本次录音已丢弃。请重新开始。"),
                        Error::Denied => x_ide_text::t!("系统拒绝使用麦克风，请检查 Windows 麦克风隐私设置。"),
                        Error::Open => x_ide_text::t!("无法打开默认输入设备，请检查手机连接和麦克风设置。"),
                        Error::Timeout => x_ide_text::t!("麦克风没有及时响应，本次录音已丢弃。"),
                        Error::Cancelled => x_ide_text::t!("录音已取消。"),
                        Error::Interrupted | Error::Invalid => x_ide_text::t!("录音中断或数据无效，请重新开始。"),
                    }
                    .to_owned()
                });
                let _ = done.send(result);
            })
            .map_err(|_| x_ide_text::t!("无法开始录音。"))?;
        Ok(Self {
            generation,
            plan,
            finish,
            recorded: Some(recorded),
            cancel: None,
        })
    }

    pub fn finish(&self) {
        if self.recorded.is_some() {
            let _ = self.finish.send(());
        }
    }

    pub fn poll(&mut self) -> Option<Result<Clip>> {
        let result = match self.recorded.as_ref()?.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(x_ide_text::t!("录音意外终止。").into()),
        };
        self.recorded = None;
        Some(result)
    }

    pub fn recognize(
        &mut self,
        id: i64,
        bin: &Path,
        clip: Clip,
        permit: Recognition,
        service: Option<Service>,
    ) -> Result<()> {
        self.plan.check(bin, service.as_ref())?;
        if self.recorded.is_some()
            || self.cancel.is_some()
            || permit.engine != self.plan.engine
            || permit.service != self.plan.service
            || (clip.capped && !permit.capped)
            || (service.is_some() && permit.local_gain != 1)
            || !(1..=if service.is_some() { 90000 } else { 625000 }).contains(&permit.timeout_ms)
        {
            return Err(x_ide_text::t!("听写请求与本轮配置不符。").into());
        }
        let timeout = Duration::from_millis(permit.timeout_ms);
        let local = if service.is_none() {
            Some(local::Local::open(bin, &permit.engine)?)
        } else {
            None
        };
        let (cancel, stopped) = tokio::sync::oneshot::channel();
        self.cancel = Some(cancel);
        post(json!({"event":"transcribing","token":id}));
        thread::Builder::new()
            .spawn(move || {
                let result = match (service, local) {
                    (Some(remote), None) => clip
                        .wav()
                        .and_then(|wav| remote.transcribe(wav, stopped, timeout)),
                    (None, Some(local)) => clip
                        .amplified(permit.local_gain)
                        .and_then(|audio| local.recognize(audio.samples(), stopped, timeout)),
                    _ => Err(x_ide_text::t!("识别器配置无效。").into()),
                };
                match result {
                    Ok(text) => post(
                        json!({"event":"dictated","token":id,"text":text,"capped":permit.capped}),
                    ),
                    Err(error) => post(json!({"event":"dictated","token":id,"error":error})),
                }
            })
            .map_err(|_| x_ide_text::t!("无法开始识别。"))?;
        Ok(())
    }
}
