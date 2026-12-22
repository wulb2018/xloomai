//! X 语言的 IDE。

pub mod agent;
pub mod apps;
pub mod host;
mod mic;
pub mod model;
pub mod process;
pub mod settings;
pub mod ui;
pub mod voice;
#[cfg(windows)]
pub mod win;
