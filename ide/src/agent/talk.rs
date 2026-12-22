//! 和用户说话。

use std::future::Future;

use tokio::sync::mpsc::UnboundedReceiver;

use crate::ui::{Action, Command, Event};

/// 用户按了停止。
pub struct Stopped;

/// 和用户说话。正在做事时用户也可能说话，先记着，下一轮一起告诉大模型。
pub struct Talk {
    send: Box<dyn Fn(Event)>,
    pub(super) hear: UnboundedReceiver<Command>,
    pub(super) extra: Vec<String>,
    asked: u32,
}

pub(super) enum Answer {
    Choice(usize),
    Text(String),
}

impl Talk {
    pub fn new(send: impl Fn(Event) + 'static, hear: UnboundedReceiver<Command>) -> Self {
        Self { send: Box::new(send), hear, extra: Vec::new(), asked: 0 }
    }

    pub fn say(&self, event: Event) {
        (self.send)(event);
    }

    pub(super) fn step(&self, text: impl Into<String>) {
        self.say(Event::Step(text.into()));
    }

    async fn stopped(&mut self) -> Stopped {
        loop {
            match self.hear.recv().await {
                // 窗口关了也算停止。
                None | Some(Command::Stop) => return Stopped,
                Some(Command::Submit(text)) => self.extra.push(text),
                Some(Command::Mic | Command::Answer(..) | Command::Back) => {}
            }
        }
    }

    /// 用户的下一个动作。窗口关了返回 `None`。
    pub async fn hear(&mut self) -> Option<Command> {
        self.hear.recv().await
    }

    /// 等一件事做完，用户按停止就不等了。
    pub async fn or_stop<T>(&mut self, work: impl Future<Output = T>) -> Result<T, Stopped> {
        tokio::select! {
            biased;
            stopped = self.stopped() => Err(stopped),
            done = work => Ok(done),
        }
    }

    /// 问用户，等他按按钮，或者直接打字回答。`first` 是排在前面的别的按钮。
    pub(super) async fn ask(
        &mut self,
        text: &str,
        first: Vec<(String, Action)>,
        choices: &[&str],
    ) -> Result<Answer, Stopped> {
        self.asked += 1;
        let id = self.asked;
        let mut buttons = first;
        buttons.extend(
            choices.iter().enumerate().map(|(i, c)| (c.to_string(), Action::Answer(id, i))),
        );
        self.say(Event::Say(text.into()));
        self.say(Event::Buttons(buttons));
        let answer = loop {
            match self.hear.recv().await {
                None | Some(Command::Stop) => break Err(Stopped),
                Some(Command::Answer(n, i)) if n == id => break Ok(Answer::Choice(i)),
                Some(Command::Submit(text)) => break Ok(Answer::Text(text)),
                _ => {}
            }
        };
        self.say(Event::Buttons(Vec::new()));
        answer
    }
}
