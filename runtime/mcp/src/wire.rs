//! 两种连接方式共用的部分：消息的样子、出错的种类、收到通知以后做什么。

use std::sync::mpsc::Sender;

use serde_json::{json, Value};

/// 一条消息最多这么大。
pub const MAX: usize = 32 << 20;

/// 为什么没有得到结果。
#[derive(Debug)]
pub enum Fault {
    /// 服务明确回答了一个错误。
    Refused { code: i64, message: String },
    /// HTTP 的状态不对，后面是给用户看的说明。
    Status(u16, String),
    /// 会话过期了，要重新打招呼。
    Expired,
    /// 等到时间还没有结果。
    Late,
    /// 连不上，或者中途断了。
    Broken(String),
}

impl Fault {
    pub fn refused(error: &Value) -> Self {
        Self::Refused {
            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
            message: error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("no reason given")
                .into(),
        }
    }

    /// 2026-07-28 版才有的错误，说明对方是新版。
    pub fn is_new(&self) -> bool {
        matches!(
            self,
            Self::Refused {
                code: -32022..=-32020,
                ..
            }
        )
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Refused { message, .. } => write!(f, "{message}"),
            Self::Status(_, text) | Self::Broken(text) => write!(f, "{text}"),
            Self::Expired => write!(f, "the session expired"),
            Self::Late => write!(f, "no answer in time"),
        }
    }
}

/// 收到服务主动发来的通知以后放在这里。
#[derive(Clone)]
pub struct Inbox(Sender<()>, std::sync::Arc<std::sync::atomic::AtomicU64>);

impl Inbox {
    pub fn new(tx: Sender<()>) -> Self {
        Self(tx, Default::default())
    }
    pub fn generation(&self) -> u64 {
        self.1.load(std::sync::atomic::Ordering::Acquire)
    }
    pub fn invalidate(&self) {
        self.1.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
    pub fn hear(&self, message: &Value) {
        if message["method"] == "notifications/tools/list_changed" {
            self.changed();
        }
    }

    /// 工具可能变了，要重新问一遍。
    pub fn changed(&self) {
        self.invalidate();
        let _ = self.0.send(());
    }
}

/// 早期的版本可以把几条消息放在一个列表里发。
pub fn each(message: Value) -> Vec<Value> {
    match message {
        Value::Array(list) => list,
        one => vec![one],
    }
}

/// 回答的编号。有的服务把数字写成文字。
pub fn id(message: &Value) -> Option<u64> {
    let id = message.get("id")?;
    id.as_u64().or_else(|| id.as_str()?.parse().ok())
}

/// 服务反过来问我们时怎么回答：只会 ping，别的都说不会。不是提问就返回 `None`。
pub fn answer(message: &Value) -> Option<Value> {
    let method = message.get("method")?;
    let id = message.get("id").filter(|id| !id.is_null())?;
    Some(if method == "ping" {
        json!({"jsonrpc": "2.0", "id": id, "result": {}})
    } else {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}})
    })
}
