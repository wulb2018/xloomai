//! 大模型：发一轮，收一轮。两种接口的格式不同，在这里换成同一种。

mod claude;
pub mod openai;

use serde_json::Value;

use crate::settings::{Kind, Service};

/// 给大模型用的工具。
#[derive(Clone, Debug)]
pub struct Tool {
    pub name: &'static str,
    pub about: &'static str,
    /// 参数的 JSON Schema。
    pub input: Value,
}

/// 这一轮要告诉它的。
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    User(String),
    Result { id: String, text: String, failed: bool },
    /// 给它看的图：说明，图片的内容。
    Picture { about: String, data: Vec<u8> },
}

/// 图片的格式看内容，不看文件名。
fn picture_kind(data: &[u8]) -> &'static str {
    match data {
        [0xff, 0xd8, ..] => "image/jpeg",
        [b'G', b'I', b'F', ..] => "image/gif",
        [b'R', b'I', b'F', b'F', ..] => "image/webp",
        _ => "image/png",
    }
}

/// 它要调用一个工具。
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// 说完了。
    Done,
    /// 等工具的结果。
    Tools,
    /// 说到一半，请它接着说。
    Pause,
    /// 太长，被截断了。
    Length,
    /// 不愿意做。
    Refused,
    /// 对话太长，装不下了。
    Full,
    Other(String),
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<Call>,
    pub stop: Stop,
    /// 这次对话一共多长，用来决定什么时候重新开始。
    pub tokens: i64,
}

/// 边收边报的进度。
#[derive(Clone, Debug, PartialEq)]
pub enum Delta {
    /// 它在说明正在做什么。
    Note(String),
    /// 开始写一个工具的参数。
    Call(String),
    /// 工具参数的一段原文，JSON 的一部分。
    Args(String),
}

/// 出错时怎么办。
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// 给用户看的原因。
    pub why: String,
    /// 过一会儿再试可能就好了。
    pub again: bool,
    /// key 不对，要用户重新设置。
    pub key: bool,
}

/// 最里面的那个原因，外面几层都是库自己的说法，用户看不懂。
fn cause(e: &dyn std::error::Error) -> String {
    let mut e = e;
    while let Some(inner) = e.source() {
        e = inner;
    }
    let text = e.to_string();
    let text = text.split(" (os error").next().unwrap_or_default();
    text.trim().trim_end_matches(['。', '.']).to_string()
}

impl Failure {
    pub fn new(why: impl Into<String>) -> Self {
        Self { why: why.into(), again: false, key: false }
    }
    pub fn again(why: impl Into<String>) -> Self {
        Self { why: why.into(), again: true, key: false }
    }
    pub fn key(why: impl Into<String>) -> Self {
        Self { why: why.into(), again: false, key: true }
    }
}

/// 这个服务有哪些模型。
pub async fn list(service: &Service) -> Result<Vec<String>, Failure> {
    let secret = service.secret().map_err(Failure::key)?;
    match service.kind {
        Kind::Anthropic => claude::list(service, secret).await,
        Kind::OpenAi => openai::list(service, secret).await,
    }
}

/// 一次对话。前面说过的都记在里面，只往后加，不改。
pub enum Chat {
    Claude(Box<claude::Chat>),
    OpenAi(openai::Chat),
}

impl Chat {
    pub fn new(service: &Service, system: &str, tools: &[Tool]) -> Result<Self, Failure> {
        let secret = service.secret().map_err(Failure::key)?;
        Ok(match service.kind {
            Kind::Anthropic => {
                Self::Claude(Box::new(claude::Chat::new(service, secret, system, tools)?))
            }
            Kind::OpenAi => Self::OpenAi(openai::Chat::new(service, secret, system, tools)?),
        })
    }

    /// 加上要说的话，但先不发。
    pub fn add(&mut self, input: Vec<Input>) {
        match self {
            Self::Claude(chat) => chat.add(input),
            Self::OpenAi(chat) => chat.add(input),
        }
    }

    /// 到现在为止的对话，不带手册和工具。
    pub fn messages(&self) -> Value {
        match self {
            Self::Claude(chat) => chat.messages(),
            Self::OpenAi(chat) => chat.messages(),
        }
    }

    /// 接着存下来的对话说。手册和工具要和那时一样，否则接口可能不接受。
    pub fn restore(&mut self, messages: Value) {
        let messages = match messages {
            Value::Array(all) => all,
            _ => Vec::new(),
        };
        match self {
            Self::Claude(chat) => chat.restore(messages),
            Self::OpenAi(chat) => chat.restore(messages),
        }
    }

    /// 最近加的图收回来，换成文字：这个模型不会看图。没有图就返回假。
    pub fn drop_pictures(&mut self) -> bool {
        match self {
            Self::Claude(_) => false,
            Self::OpenAi(chat) => chat.drop_pictures(),
        }
    }

    /// 发出去，等它回答完。失败时对话不变，可以再发一次；中途丢掉这个 future 也一样。
    pub async fn turn(&mut self, on: &mut (impl FnMut(Delta) + ?Sized)) -> Result<Reply, Failure> {
        match self {
            Self::Claude(chat) => chat.turn(on).await,
            Self::OpenAi(chat) => chat.turn(on).await,
        }
    }
}
