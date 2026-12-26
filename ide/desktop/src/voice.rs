mod local;
use crate::{desktop::post, service::Service};
use serde_json::{json, Value};
use std::{
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};

// Dropping the controller closes both the capture channel and the HTTP cancellation signal.
pub struct Control {
    capture: Sender<bool>,
    _cancel: tokio::sync::oneshot::Sender<()>,
}

impl Control {
    pub fn finish(&self) {
        let _ = self.capture.send(true);
    }
}

pub enum Route {
    Local(local::Local),
    Remote(Service),
}

#[derive(serde::Deserialize)]
pub struct Plan {
    pub seconds: u64,
    engine: String,
    service: String,
}

impl Plan {
    pub fn bind(&self, bin: &std::path::Path, service: Option<Service>) -> Result<Route, String> {
        match service {
            None if self.service.is_empty() => {
                local::Local::open(bin, &self.engine, self.seconds).map(Route::Local)
            }
            Some(s)
                if self.engine.is_empty()
                    && !self.service.is_empty()
                    && self.service == s.vendor.id
                    && (1..=300).contains(&self.seconds)
                    && self.seconds == s.seconds =>
            {
                Ok(Route::Remote(s))
            }
            _ => Err("本轮听写配置无效。".into()),
        }
    }
}

pub fn start(route: Route, limit: u64, token: Value) -> Control {
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut capped = false;
        let run = || -> Result<String, String> {
            let capture = x_mic::start()?;
            let start = Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_millis(60)) {
                    Ok(true) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let ms = start.elapsed().as_millis() as u64;
                        if ms >= limit * 1000 {
                            capped = true;
                            break;
                        }
                        post(
                            json!({"event":"level","token":token,"volume":capture.level(),"ms":ms}),
                        );
                    }
                    _ => return Ok(String::new()),
                }
            }
            let mut wav = capture.finish()?;
            if matches!(
                rx.try_recv(),
                Ok(false) | Err(mpsc::TryRecvError::Disconnected)
            ) {
                return Ok(String::new());
            }
            if wav.len() < 44
                || wav[44..]
                    .chunks_exact(2)
                    .all(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs() < 64)
            {
                return Err("没有录到声音，请检查默认输入设备或手机连接。".into());
            }
            // A callback may have delivered one more block at the provider's cutoff.
            let max = limit as usize * 32000;
            if wav.len() > 44 + max {
                wav.truncate(44 + max);
                wav[4..8].copy_from_slice(&((max + 36) as u32).to_le_bytes());
                wav[40..44].copy_from_slice(&(max as u32).to_le_bytes());
                capped = true;
            }
            post(json!({"event":"transcribing","token":token}));
            match route {
                Route::Remote(s) => s.transcribe(wav, cancelled),
                Route::Local(engine) => engine.recognize(wav, &rx),
            }
        };
        match run() {
            Ok(text) => post(json!({"event":"dictated","token":token,"text":text,"capped":capped})),
            Err(error) => post(json!({"event":"dictated","token":token,"error":error})),
        }
    });
    Control {
        capture: tx,
        _cancel: cancel,
    }
}
