//! The desktop keeps call identity next to each physical control pipe.
//! Settings receives only the relation to the current turn and the result type.
use super::{json, mpsc, post, Deserialize, Duration, Host, Instant, Result, Session, Value};

#[derive(Default)]
pub(super) struct Calls {
    issued: u32,
    result: Option<u32>,
    progress: Option<u32>,
}

impl Calls {
    fn next(&mut self) -> Result<u32> {
        self.issued = self.issued.checked_add(1).ok_or(x_ide_text::t!("主控调用编号已用尽。"))?;
        Ok(self.issued)
    }

    fn role(&self, packet: &Value, app: bool) -> &'static str {
        let Some(id) = packet["id"].as_u64().and_then(|i| u32::try_from(i).ok()) else {
            return if packet.get("id").is_none() && packet["event"].is_string() {
                "event"
            } else {
                "invalid"
            };
        };
        // Text replies have their own pipe with no progress calls. The only
        // other operation on that pipe is a mutually exclusive replacement.
        if app {
            return if id == 1 { "result" } else { "invalid" };
        }
        if Some(id) == self.result {
            "result"
        } else if Some(id) == self.progress {
            "progress"
        } else if (1..=self.issued).contains(&id) {
            "old"
        } else {
            "invalid"
        }
    }
}

impl Host {
    pub(super) fn turn(&mut self, tool: &str, args: Value, limit_ms: u32) -> Result<()> {
        let id = self.calls.next()?;
        // Invalidate both slots before writing. A failed write does not
        // prove the previous or the new request had no effect.
        self.calls.result = None;
        self.calls.progress = None;
        self.client.call(id, "xide.Studio", tool, args, limit_ms)?;
        self.calls.result = Some(id);
        Ok(())
    }

    fn request_progress(&mut self) -> Result<()> {
        if self.calls.result.is_none() || self.calls.progress.is_some() {
            return Ok(());
        }
        let id = self.calls.next()?;
        self.client
            .call(id, "xide.Studio", "status", json!({}), 3000)?;
        self.calls.progress = Some(id);
        Ok(())
    }
}

fn outcome(packet: &Value) -> &'static str {
    match (packet.get("ok"), packet.get("error")) {
        (None, Some(Value::String(error))) if !error.is_empty() => "error",
        (Some(Value::Object(_)), None) => "panel",
        (Some(Value::String(s)), None) if s.is_empty() => "empty",
        (Some(Value::String(_)), None) => "text",
        _ => "invalid",
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum TurnStep {
    SkipPacket,
    Progress { show: bool, delay_ms: u64 },
    DisplayAnswer,
    DeliverPanel,
    ReportError { close: bool },
    CloseChannel { reason: String },
}

impl Session {
    pub(super) fn pump_turn(&mut self, app: bool) -> Result<()> {
        let host = if app { &mut self.app } else { &mut self.studio };
        let h = host.as_mut().ok_or(x_ide_text::t!("宿主未启动"))?;
        if !app && self.poll.is_some_and(|t| t <= Instant::now()) {
            self.poll = None;
            if let Err(error) = h.request_progress() {
                self.reset_studio();
                return Err(error);
            }
        }
        let (role, packet) = match h.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => ("closed", Value::Null),
            Ok(packet) => (h.calls.role(&packet, app), packet),
        };
        let outcome = outcome(&packet);
        let step = self
            .settings
            .call(
                "turn_reply",
                json!({"role":role, "outcome":outcome, "application":app}),
            )
            .and_then(|v| serde_json::from_value::<TurnStep>(v).map_err(super::why));

        // A decision can never promote progress, unrelated payloads or an
        // application answer to a privileged Studio panel.
        let reason = match step {
            Ok(TurnStep::SkipPacket) if matches!(role, "old" | "event") => return Ok(()),
            Ok(TurnStep::Progress { show, delay_ms })
                if role == "progress"
                    && !app
                    && (1..=60000).contains(&delay_ms)
                    && (!show || outcome == "text") =>
            {
                h.calls.progress = None;
                self.poll = Some(Instant::now() + Duration::from_millis(delay_ms));
                if show {
                    post(json!({"event":"phase","text":packet["ok"]}));
                }
                return Ok(());
            }
            Ok(TurnStep::DisplayAnswer)
                if role == "result" && app && matches!(outcome, "text" | "empty") =>
            {
                self.busy = None;
                post(json!({"event":"answer","text":packet["ok"]}));
                return Ok(());
            }
            Ok(TurnStep::DeliverPanel) if role == "result" && !app && outcome == "panel" => {
                h.calls.result = None;
                h.calls.progress = None;
                self.poll = None;
                self.busy = None;
                return self.studio_panel(&packet["ok"]);
            }
            Ok(TurnStep::ReportError { close }) if role == "result" && outcome == "error" => {
                let message = packet["error"].as_str().unwrap_or_default().to_owned();
                self.busy = None;
                if !close && app {
                    return Err(message);
                }
                message
            }
            Ok(TurnStep::CloseChannel { reason }) => reason,
            Err(reason) => reason,
            _ => x_ide_text::t!("窗口回复与当前调用不符。").into(),
        };
        if app {
            self.disconnect_application();
        } else {
            self.reset_studio();
        }
        Err(reason)
    }
}
