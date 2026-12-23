//! 应用的窗口和看不见的试用窗口。只有 Windows 有，别的系统上都说做不到。

use serde_json::Value;

use crate::setup::KeyAsk;

#[cfg(windows)]
pub use crate::win::pages::{hidden, Pages};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    /// 用户看到的应用窗口。
    App,
    /// 试用新版本，在屏幕外面。
    Trial,
    /// 上网查资料，在屏幕外面。
    Web,
    /// 设置的窗口，是 IDE 自己的，不是大模型写的。
    Settings,
    /// 请用户填一个 key 的窗口，也是 IDE 自己的。
    Key,
}

/// 请用户选什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// 一个文件夹，只看。
    See,
    /// 一个文件夹，能看也能改。
    Change,
    /// 一个程序。
    Program,
}

/// 界面要做的一件事。
#[derive(Debug)]
pub struct Wanted {
    pub from: Which,
    pub id: Value,
    pub what: What,
}

#[derive(Debug)]
pub enum What {
    /// 调用应用的一个工具。
    Call { tool: String, args: Value },
    /// 请用户选一个文件夹（或者程序）给这个依赖，`write` 是要能改里面的。
    Pick { need: String, write: bool },
    /// 这个依赖现在用的是哪个。
    Picked { need: String },
    /// 不再用它。
    Unpick { need: String },
    /// 用户在“填 key”的窗口里填好了。
    Key(KeyAsk, Value),
}

impl What {
    /// 界面发来的消息（`win/bridge.js`）。
    pub fn read(v: &mut Value) -> Option<Self> {
        let name = |v: &Value| v.as_str().map(str::to_string);
        if let Some(tool) = name(&v["tool"]) {
            return Some(Self::Call { tool, args: v["args"].take() });
        }
        let need = name(&v["need"])?;
        Some(match v["folder"].as_str()? {
            "pick" => Self::Pick { need, write: v["write"] == true },
            "picked" => Self::Picked { need },
            "unpick" => Self::Unpick { need },
            _ => return None,
        })
    }
}

#[cfg(not(windows))]
pub use stub::*;

#[cfg(not(windows))]
mod stub {
    use serde_json::Value;

    use super::{Asked, KeyAsk, Wanted, Which};
    use crate::site::Site;

    const NO: &str = "这个系统上还没有应用的窗口";

    #[derive(Clone, Default)]
    pub struct Pages;

    pub fn hidden(_: std::path::PathBuf, _: tokio::sync::mpsc::UnboundedSender<Wanted>) -> Pages {
        Pages
    }

    impl Pages {
        pub async fn open(&self, _: Which, _: Site) -> Result<(), String> {
            Err(NO.into())
        }
        pub async fn visit(&self, _: &str) -> Result<(), String> {
            Err(NO.into())
        }
        pub async fn script(&self, _: Which, _: &str) -> Result<Value, String> {
            Err(NO.into())
        }
        pub async fn shot(&self, _: Which) -> Result<Vec<u8>, String> {
            Err(NO.into())
        }
        pub fn post(&self, _: Which, _: Value) {}
        pub fn close(&self, _: Which) {}
        pub async fn confirm(&self, _: &str) -> bool {
            false
        }
        pub async fn pick(&self, _: Asked) -> Result<Option<std::path::PathBuf>, String> {
            Err(NO.into())
        }
        pub async fn key(&self, _: KeyAsk) -> Result<bool, String> {
            Err(NO.into())
        }
        pub fn key_stored(&self) {}
        pub fn problems(&self, _: Which) -> Vec<String> {
            Vec::new()
        }
    }
}
