//! A page ticket only routes the reply. X owns the single-use serial.
//! Never hold the configuration lock during a network round trip.
use super::{json, mpsc, post, thread, Receiver, Result, Service, Session, Value};
use tokio::sync::oneshot;

pub(super) struct Probe {
    ticket: u64,
    serial: i64,
    revision: i64,
    cancel: oneshot::Sender<()>,
    result: Receiver<Value>,
}

impl Session {
    pub(super) fn start_probe(
        &mut self,
        request: &Value,
        service: Service,
        list: bool,
        voice: bool,
    ) -> Result<()> {
        let ticket = request["ticket"]
            .as_u64()
            .filter(|t| (1..=9007199254740991).contains(t))
            .ok_or(x_ide_text::t!("模型测试编号无效。"))?;
        let (guard, unchanged) = self.document.lock()?;
        if !unchanged || request["revision"].as_i64() != Some(self.revision) {
            return Err(x_ide_text::t!("模型设置已更改，请重新打开 IDE。").into());
        }
        let serial = self
            .profiles
            .profile("begin_probe", json!({"expected":self.revision}))?
            .as_i64()
            .filter(|s| *s > 0)
            .ok_or(x_ide_text::t!("无法启动模型测试。"))?;
        drop(guard);
        let (cancel, cancelled) = oneshot::channel();
        let (send, result) = mpsc::channel();
        self.probe = Some(Probe {
            ticket,
            serial,
            revision: self.revision,
            cancel,
            result,
        });
        thread::spawn(move || {
            let reply = service
                .probe(list, voice, cancelled)
                .unwrap_or_else(|e| json!({"error":e}));
            let _ = send.send(reply);
        });
        Ok(())
    }

    pub(super) fn cancel_probe(&mut self, ticket: Option<u64>) {
        if ticket.is_some() && self.probe.as_ref().map(|p| p.ticket) != ticket {
            return;
        }
        if let Some(p) = self.probe.take() {
            drop(p.cancel);
            // Even when the settings host is unavailable the transport and
            // receiver are gone. A subsequent start always issues a new serial.
            let _ = self.profiles.profile(
                "finish_probe",
                json!({
                    "expected":p.revision,"serial":p.serial,"deliver":false
                }),
            );
        }
    }

    pub(super) fn poll_probe(&mut self) {
        let Some(p) = &self.probe else { return };
        let result = match p.result.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => json!({"error":x_ide_text::t!("模型测试已停止。")}),
        };
        let p = self.probe.take().unwrap();
        let result = self
            .accept_probe(&p)
            .map(|()| result)
            .unwrap_or_else(|e| json!({"error":e}));
        post(json!({"event":"probe","ticket":p.ticket,"result":result}));
    }

    fn accept_probe(&mut self, p: &Probe) -> Result<()> {
        let (_guard, unchanged) = self.document.lock()?;
        let deliver = unchanged && self.revision == p.revision;
        let allowed = self.profiles.profile(
            "finish_probe",
            json!({
                "expected":p.revision,"serial":p.serial,"deliver":deliver
            }),
        )?;
        if !deliver || allowed != true {
            return Err(x_ide_text::t!("模型设置已更改，本次测试结果已丢弃。请重新打开 IDE。").into());
        }
        Ok(())
    }
}
