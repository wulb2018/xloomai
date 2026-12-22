//! X 语言的语言服务器 `x lsp`：给编辑器提供诊断、悬停、跳转、补全、参数提示、大纲和格式化。
//!
//! 协议是 LSP 3.17，走标准输入输出。诊断和 `x check` 完全一样（spec/lsp.md）。

mod complete;
mod index;
mod mend;
mod rpc;
mod server;
mod show;
mod text;
mod uri;

/// 一直运行到编辑器要求退出，或者输入结束。返回退出码。
pub fn run() -> u8 {
    server::run()
}
