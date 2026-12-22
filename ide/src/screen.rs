//! 应用的窗口和看不见的试用窗口。只有 Windows 有，别的系统上都说做不到。

#[cfg(windows)]
pub use crate::win::pages::{hidden, Pages, Wanted, Which};

#[cfg(not(windows))]
pub use stub::*;

#[cfg(not(windows))]
mod stub {
    use serde_json::Value;

    use crate::site::Site;

    const NO: &str = "这个系统上还没有应用的窗口";

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Which {
        App,
        Trial,
        Web,
    }

    #[derive(Debug)]
    pub struct Wanted {
        pub from: Which,
        pub id: Value,
        pub tool: String,
        pub args: Value,
    }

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
        pub fn problems(&self, _: Which) -> Vec<String> {
            Vec::new()
        }
    }
}
