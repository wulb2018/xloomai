//! The delivered program, open in its own window while the editor works.
//! Page calls and version changes share one process pipe, one request at a
//! time. The trusted X strand picks the tool and judges every receipt.
use super::*;
use crate::{desktop::show, io::Device};
use std::collections::VecDeque;

// Lower numbers belong to the controller's own requests on the same pipe.
const FIRST: i64 = 1000;
const LIMIT: Duration = Duration::from_secs(45);
const QUEUE: usize = 24;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum StageStep {
    KeepWaiting,
    NoteFault { reason: String },
    AskUser,
    Deliver,
    Refuse { reason: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum WakeStep {
    StartAgain,
    KeepWaiting,
    BackInUse,
    GiveUp { reason: String },
}

struct Call {
    generation: u64,
    number: u64,
    payload: String,
}

struct Draft {
    ticket: String,
    id: i64,
    value: Value,
    allowed: Option<bool>,
}

/// The one call that has left the queue.
struct Active {
    call: Call,
    serial: i64,
    /// The next line for the pipe, or none while an answer is due.
    line: Option<String>,
    until: Instant,
    draft: Option<Draft>,
}

impl Active {
    fn asks_user(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.allowed.is_none())
    }
}

#[derive(Default)]
pub(super) struct Stage {
    device: Device,
    /// Identity and tools of the page on display.
    open: Option<(u64, Value)>,
    calls: VecDeque<Call>,
    active: Option<Active>,
    serial: i64,
    /// The controller has the pipe until its whole exchange has ended.
    held: bool,
    /// Its request, while the last call still waits for an answer.
    request: Option<String>,
    opening: bool,
    /// How to start the same program again, and the strands it must have.
    start: Option<String>,
    strands: Value,
    tries: i64,
    /// Strands active so far while the program comes back after it ended by
    /// itself. The page stays, and its further calls wait.
    waking: Option<(Vec<String>, Instant)>,
}

fn answer(call: &Call, result: std::result::Result<Value, &str>) {
    let mut reply = json!({"id":call.number});
    match result {
        Ok(value) => reply["ok"] = value,
        Err(why) => reply["error"] = json!(why),
    }
    show(json!({"event":"reply","generation":call.generation,"reply":reply}));
}

fn fault_text(packet: &Value) -> String {
    if packet["event"] != "fault" {
        return String::new();
    }
    let text = |key: &str| packet[key].as_str().unwrap_or_default();
    let mut fault = format!("{} {}", text("strand"), text("reason"));
    if let (Some(file), Some(line)) = (packet["at"]["file"].as_str(), packet["at"]["line"].as_u64())
    {
        fault.push_str(&format!("（{file}:{line}）"));
    }
    fault.trim().to_owned()
}

pub(super) fn not_open() {
    show(json!({"event":"state","text":x_ide_text::t!("软件还没有打开。\n原因在下面的小窗里。")}));
}

impl Stage {
    pub(super) fn new(installed: bool) -> Self {
        Self {
            opening: installed,
            ..Default::default()
        }
    }

    /// Take the page off its process. Nothing it still waits for will arrive.
    fn close(&mut self, why: &str) {
        self.open = None;
        self.waking = None;
        self.drop_active(why);
        for call in self.calls.drain(..) {
            answer(&call, Err(why));
        }
    }

    fn drop_active(&mut self, why: &str) {
        if let Some(active) = self.active.take() {
            if active.asks_user() {
                let ticket = active.draft.map(|d| d.ticket);
                post(json!({"event":"draftGone","ticket":ticket}));
            }
            answer(&active.call, Err(why));
        }
    }

    pub(super) fn control(&mut self, raw: &str, start: bool, group: &str, bin: &Path, root: &Path) {
        self.held = true;
        if start {
            self.close(x_ide_text::t!("软件正在重新打开。"));
            self.opening = true;
            show(json!({"event":"state","text":x_ide_text::t!("正在打开…")}));
        }
        let waits = self
            .active
            .as_ref()
            .is_some_and(|a| a.line.is_none() && !a.asks_user());
        if waits || self.waking.is_some() {
            self.request = Some(raw.to_owned());
        } else {
            self.device.begin(raw, group, bin, root);
        }
    }

    pub(super) fn poll(&mut self) -> Option<Value> {
        if self.request.is_some() {
            return None;
        }
        self.device.poll()
    }

    pub(super) fn release(&mut self) {
        self.held = false;
        self.request = None;
    }

    /// The controller lost its place in an exchange, so its outcome is unknown.
    pub(super) fn abort(&mut self) {
        if self.held {
            self.release();
            self.close(x_ide_text::t!("软件已关闭。"));
            self.device.settle();
            self.opening = true;
        }
    }

    pub(super) fn settle(&mut self) {
        self.device.settle();
    }

    pub(super) fn present(&mut self, generation: u64, page: &mut Value) {
        self.close(x_ide_text::t!("界面已经换成新的版本。"));
        self.release();
        self.opening = false;
        self.open = Some((generation, page["methods"].clone()));
        self.start = page["start"].as_str().map(str::to_owned);
        self.strands = page["strands"].take();
        self.tries = 0;
        show(json!({
            "event":"open", "generation":generation, "pages":page["pages"].take(), "look":page["look"]
        }));
    }

    /// Nothing is open and no work remains that could still open it.
    pub(super) fn rest(&mut self) {
        if std::mem::take(&mut self.opening) && self.open.is_none() {
            not_open();
        }
    }

    pub(super) fn drop_page(&mut self) {
        self.close(x_ide_text::t!("软件的状态需要核对，已停止操作。"));
        self.opening = true;
    }

    fn next_serial(&mut self) -> i64 {
        self.serial = self.serial.max(FIRST) + 1;
        self.serial
    }
}

impl Session {
    pub(super) fn trouble(&mut self, stage: bool, kind: &str, text: &str) {
        let text: String = text.chars().take(500).collect();
        let item = json!({"stage":stage,"kind":kind,"text":text});
        if !text.trim().is_empty()
            && self.page_errors.len() < 30
            && !self.page_errors.contains(&item)
        {
            self.page_errors.push(item);
        }
    }

    /// Untrusted requests of the program's page. They reach only its own tools.
    pub(super) fn stage_request(&mut self, request: &Value) {
        let generation = request["generation"].as_u64().unwrap_or_default();
        let current = self
            .stage
            .open
            .as_ref()
            .is_some_and(|(n, _)| *n == generation);
        if request["op"] == "stageError" {
            if current {
                self.trouble(true, "script", request["text"].as_str().unwrap_or_default());
            }
            return;
        }
        let call = Call {
            generation,
            number: request["number"].as_u64().unwrap_or_default(),
            payload: request["payload"].as_str().unwrap_or_default().to_owned(),
        };
        if !current {
            answer(&call, Err(x_ide_text::t!("软件还没有打开。")));
        } else if self.stage.calls.len() >= QUEUE {
            answer(&call, Err(x_ide_text::t!("同时进行的操作太多，请稍后再试。")));
        } else {
            self.stage.calls.push_back(call);
        }
    }

    /// Whether this ticket belongs to a draft of the program's own page.
    pub(super) fn choose_stage(&mut self, request: &Value) -> bool {
        let Some(ticket) = request["ticket"].as_str().filter(|t| t.starts_with('s')) else {
            return false;
        };
        let serial = self.stage.next_serial();
        let Some(active) = &mut self.stage.active else {
            return true;
        };
        let Some(draft) = &mut active.draft else {
            return true;
        };
        if draft.ticket != ticket || draft.allowed.is_some() {
            return true;
        }
        let allow = request["allow"] == true;
        let line = self
            .settings
            .call(
                "stage_choice",
                json!({"serial":serial,"ticket":draft.id,"allow":allow}),
            )
            .and_then(checked_reply::<String>);
        match line {
            Ok(line) => {
                draft.allowed = Some(allow);
                active.serial = serial;
                active.line = Some(line);
            }
            Err(why) => {
                answer(&active.call, Err(&why));
                self.stage.active = None;
            }
        }
        true
    }

    /// Runs on every turn of the loop, however busy the editor is.
    pub(super) fn pump_stage(&mut self) {
        loop {
            if self.stage.held && self.stage.request.is_none() {
                return;
            }
            if self.stage.waking.is_some() {
                let Some(reply) = self.stage.device.poll() else {
                    return;
                };
                self.wake_reply(&reply);
                continue;
            }
            if let Some(active) = &mut self.stage.active {
                if let Some(line) = active.line.take() {
                    active.until = Instant::now() + LIMIT;
                    if let Err(why) = self.stage.device.write(line, active.until) {
                        self.lose(&why);
                        return;
                    }
                }
                if !active.asks_user() {
                    let Some(reply) = self.stage.device.poll() else {
                        return;
                    };
                    self.stage_reply(&reply);
                    continue;
                }
            }
            if let Some(raw) = self.stage.request.take() {
                let (group, bin, root) = (&self.group, &self.bin, &self.root);
                self.stage.device.begin(&raw, group, bin, root);
                return;
            }
            if self.stage.active.is_none() {
                if let Some(call) = self.stage.calls.pop_front() {
                    self.begin_call(call);
                    continue;
                }
            }
            match self.stage.device.idle() {
                _ if self.stage.open.is_none() => return,
                None => return,
                Some(Ok(line)) => {
                    let packet = serde_json::from_str(&line).unwrap_or_default();
                    if let Ok(StageStep::NoteFault { reason }) = self.judge(&packet) {
                        self.trouble(true, "fault", &reason);
                    }
                }
                Some(Err(())) => {
                    self.lose(x_ide_text::t!("程序自己停了。"));
                    return;
                }
            }
        }
    }

    fn begin_call(&mut self, call: Call) {
        let Some((_, methods)) = self
            .stage
            .open
            .as_ref()
            .filter(|(n, _)| *n == call.generation)
        else {
            answer(&call, Err(x_ide_text::t!("界面已经换成新的版本。")));
            return;
        };
        let methods = methods.clone();
        let serial = self.stage.next_serial();
        let line = self
            .settings
            .call(
                "stage_call",
                json!({"serial":serial,"methods":methods,"payload":call.payload}),
            )
            .and_then(checked_reply::<String>);
        match line {
            Ok(line) => {
                self.stage.active = Some(Active {
                    call,
                    serial,
                    line: Some(line),
                    until: Instant::now(),
                    draft: None,
                })
            }
            Err(why) => {
                answer(&call, Err(&why));
                self.trouble(true, "call", &why);
            }
        }
    }

    /// Application data stays here. The strand sees only what kind of line this is.
    fn judge(&self, packet: &Value) -> Result<StageStep> {
        let active = self.stage.active.as_ref();
        let decided = active.and_then(|a| a.draft.as_ref()?.allowed);
        let text = |key: &str| packet[key].as_str().unwrap_or_default();
        let fault = fault_text(packet);
        let step = self.settings.call(
            "stage_reply",
            json!({"facts":{
                "matched":active.is_some_and(|a| packet["id"].as_i64() == Some(a.serial)),
                "event":text("event"), "fault":fault, "error":text("error"),
                "has_ok":packet.get("ok").is_some(), "asks":packet["draft"].is_i64(),
                "decided":decided.is_some(), "allowed":decided == Some(true)
            }}),
        )?;
        serde_json::from_value(step).map_err(why)
    }

    fn stage_reply(&mut self, reply: &Value) {
        if let Some(why) = reply["error"].as_str() {
            self.lose(why);
            return;
        }
        let mut packet: Value =
            serde_json::from_str(reply["body"].as_str().unwrap_or_default()).unwrap_or_default();
        let step = self.judge(&packet);
        let Some(mut active) = self.stage.active.take() else {
            return;
        };
        match step {
            Ok(StageStep::KeepWaiting) => {
                self.stage.device.resume(active.until);
                self.stage.active = Some(active);
            }
            Ok(StageStep::NoteFault { reason }) => {
                self.trouble(true, "fault", &reason);
                self.stage.device.resume(active.until);
                self.stage.active = Some(active);
            }
            Ok(StageStep::AskUser) => {
                let value = packet["ok"].take();
                let ticket = format!("s{}", active.serial);
                post(json!({"event":"screen","text":"","page":{
                    "askDraft":true, "stage":true, "decision":ticket,
                    "description":serde_json::to_string_pretty(&value).unwrap_or_default()
                }}));
                active.draft = Some(Draft {
                    ticket,
                    id: packet["draft"].as_i64().unwrap_or(-1),
                    value,
                    allowed: None,
                });
                self.stage.active = Some(active);
            }
            Ok(StageStep::Deliver) => {
                let value = match active.draft {
                    Some(draft) => draft.value,
                    None => packet["ok"].take(),
                };
                answer(&active.call, Ok(value));
            }
            Ok(StageStep::Refuse { reason }) => {
                // The user's own refusal is not a fault of the program.
                if active.draft.is_none() || packet["error"].is_string() {
                    self.trouble(true, "call", &reason);
                }
                answer(&active.call, Err(&reason));
            }
            Err(why) => answer(&active.call, Err(&why)),
        }
    }

    /// The process is gone. The strand decides whether to start it again.
    fn lose(&mut self, why: &str) {
        self.stage.device = Device::default();
        self.stage.drop_active(x_ide_text::t!("软件停了，这次操作没有结果。"));
        self.trouble(true, "fault", why);
        self.stage.tries += 1;
        match self.wake("stopped", why, &[]) {
            Ok(WakeStep::StartAgain) => {
                let Some(raw) = self.stage.start.clone() else {
                    return self.give_up(why);
                };
                self.stage.waking = Some((Vec::new(), Instant::now() + LIMIT));
                let (group, bin, root) = (&self.group, &self.bin, &self.root);
                self.stage.device.begin(&raw, group, bin, root);
            }
            Ok(WakeStep::GiveUp { reason }) => self.give_up(&reason),
            Ok(_) => self.give_up(why),
            Err(other) => self.give_up(&other),
        }
    }

    fn wake(&self, event: &str, trouble: &str, started: &[String]) -> Result<WakeStep> {
        let step = self.settings.call(
            "stage_wake",
            json!({"facts":{
                "tries":self.stage.tries, "event":event, "trouble":trouble, "started":started,
                "strands":self.stage.strands.as_array().map_or(&[][..], Vec::as_slice)
            }}),
        )?;
        serde_json::from_value(step).map_err(why)
    }

    fn wake_reply(&mut self, reply: &Value) {
        let Some((mut started, until)) = self.stage.waking.take() else {
            return;
        };
        let packet: Value =
            serde_json::from_str(reply["body"].as_str().unwrap_or_default()).unwrap_or_default();
        let (event, trouble) = match reply["error"].as_str() {
            Some(why) => ("error", why.to_owned()),
            None => (
                packet["event"].as_str().unwrap_or_default(),
                fault_text(&packet),
            ),
        };
        if event == "active" {
            started.extend(packet["strand"].as_str().map(str::to_owned));
        }
        match self.wake(event, &trouble, &started) {
            Ok(WakeStep::BackInUse) => {}
            Ok(WakeStep::KeepWaiting) => {
                self.stage.waking = Some((started, until));
                self.stage.device.resume(until);
            }
            Ok(WakeStep::GiveUp { reason }) => self.give_up(&reason),
            Ok(WakeStep::StartAgain) => self.give_up(&trouble),
            Err(other) => self.give_up(&other),
        }
    }

    /// The window stays and says how to go on.
    fn give_up(&mut self, why: &str) {
        self.stage.device = Device::default();
        self.stage.close(x_ide_text::t!("软件停了，这次操作没有结果。"));
        self.stage.opening = false;
        show(json!({"event":"state","text":x_ide_text::t!("软件停了。\n原因和办法在下面的小窗里。")}));
        post(
            json!({"event":"stageClosed","text":x_ide_text::t!("软件停了，没有重新启动起来，已保存的数据还在。{1}\n可以说一句“修好它”，也可以输入 /启动 再试一次。", why)}),
        );
    }
}
