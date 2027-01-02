//! X 运行时。
//!
//! 把论文《A Programming Paradigm for Spatiotemporal Composability》的演算落到原生代码上：
//! - [`runtime`]：线的生命周期状态机（论文第 4.2 节、算法 4/5）、效应账本、依赖表；
//! - [`region`]：每根线一块内存区，卸载时整块回收；
//! - [`mapper`]：默认 PE 镜像映射器，拒绝 DllMain，调用 ABI 入口读取描述符；
//! - [`loader`]：系统加载器（LoadLibrary）对照实现，只在 Windows 上有，并核实镜像确实解除了映射；
//! - [`guard`]：故障隔离，线里的 panic / 硬件异常只让该线失败，进程照常；
//! - [`tools`]：工具表，注销时等待在途调用结束，保证不会调用已卸载的代码；
//! - [`desk`]：草稿台，offer 先出草稿，凭一次性许可提交，换代或目标变化时显式报告。
//!
//! 支持 Windows x64（MSVC）和 Linux x86_64（glibc），两个系统运行同一份 `.xs`。系统接口集中在
//! `win.rs`、`linux.rs` 以及 `guard/`、`loader/` 下按平台命名的文件里。
//! 镜像运行在宿主进程内，仅加载可信的原生代码。

#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
)))]
compile_error!("x_runtime only supports Windows x64 MSVC and Linux x86_64 glibc");

pub mod binding;
pub mod consent;
pub mod admin;
pub mod devices;
pub mod graphics;
pub mod release;
mod child;
pub mod desk;
pub mod guard;
pub mod iface;
#[cfg(target_os = "linux")]
mod linux;
pub mod loader;
pub mod mapper;
mod plan;
mod program;
pub use program::speech::ProcessRecognizer;
pub mod project;
mod meter;
pub mod region;
pub mod runtime;
mod sha256;
mod sync;
pub mod tools;
pub mod wake;
#[cfg(windows)]
mod win;

#[cfg(target_os = "linux")]
use linux as os;
#[cfg(windows)]
use win as os;

pub mod service;
pub use desk::{CommitError, Desk, Permit, Preview};
pub use loader::LoaderKind;
pub use plan::{Context, Plan, Provider};
pub use project::Project;
pub use runtime::callbacks;
pub use runtime::manage::{Approval, Insertion, Removal, Replacement, Upgrade};
pub use runtime::v5::{
    Allow, Console, Environment, EventWake, ImageInfo, Listening, LocalDrain, NativeAdapter, Place,
    Startup, Stdio, StoredDraft, ToolOutput, ToolPairing, Zone,
};
pub use runtime::v5::{Browser, Desktop};
pub use runtime::v5::Identity;
pub use runtime::v5::{Audio,Speech,Recognizer,SpeechService,InputHost,InputPolicy,Shortcut};
pub use runtime::v5::{CaptureTarget,Captured,Consent,Media,MediaBudget,MediaOutput,MediaPortal,Pixels};
pub use x_mic::pcm;
pub use runtime::v5::{JobPolicy, JobSupervisor};
pub use runtime::v5::{LocalPort, ViewObject, ViewPolicy};
pub use runtime::v5::{Network, NetworkPort, Service};
pub use runtime::{
    Catalog, Change, ConnectionCounts, DownCode, Event, GrantCounts, Health, ResourceSnapshot, Runtime,
    State, StrandId,
};
pub use tools::{CallError, ToolRef};
pub use x_execution::{
    set_stack, stack, thread,
    Access, Branch, Budget, Effects, Field, GroupError, OverBudget, Owner, QueueError, ValueId,
};

/// 当前进程的私有提交内存（字节），用于检查反复加载卸载后是否增长。
pub fn private_bytes() -> usize {
    os::private_bytes()
}

pub use runtime::v5::remote::RemoteServer;
pub use runtime::v5::testing::{ActReport, TestCodec, TestReport};
pub use x_remote::{ClientSecurity, ServerSecurity};
