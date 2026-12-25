# R04　构建环境和宿主需求

运行 [probe.py](probe.py) 需要 Python 3.9+ 标准库。它输出 JSON 数组，各项给出 name、ok、detail。成功退出 0，有缺项或探测失败退出 1，命令行用法错误退出 2。诊断中可能含本机路径，分享前请检查。只对信任的工具链、链接器和宿主目录执行。临时程序在独立临时目录中编译、执行和清理，不安装依赖。

在正式工作树根目录运行，Windows 用 python，WSL 可用 python3。

- `python runtime/probe.py` 核对当前架构、Rust 主机、Cargo、平台开发工具和 Rust 原生链接执行。优先 PATH，Rust 工具缺失时再查用户 .cargo/bin。构建前请另行核对 Cargo 的锁定依赖。
- `python runtime/probe.py --bin target/debug` 再用该目录下的 x 离线构建最小 XIR 0.2 示例，并用同目录 xhost 织入和调用。PE 默认内部链接，设置 X_RUST_LLD 时报告外部选项。
- `python runtime/probe.py --host-only --bin target/release` 仅验目标和已构建的 x、xhost 配对，不要求安装 Rust 工具链。这个模式仍需要 x 编译临时示例。宿主加载或运行库失败时检查退出结果、操作系统加载器和系统库。
- 对空目录重复上一项，两端均单列缺少的两个文件，退出 1。未提供 --bin 时不声称已验证宿主。

## 2026-12-25 本地实测

| 项 | Windows 11 x64 | Linux x86_64 GNU，WSL2 |
| --- | --- | --- |
| Rust 主机与 Cargo | 1.95.0，MSVC | 1.100.1，GNU |
| 原生链接 | MSVC 14.44.35207，找到 cl 与 link；Rust 链接运行通过 | cc 15.2.0、GNU ld 2.46，Rust 链接运行通过 |
| SDK 与运行库 | SDK 和 UCRT x64 头、导入库同时存在于 10.0.22621.0、10.0.26100.0 | glibc 2.43、pkg-config 2.5.1、OpenSSL 3.5.5，C 头文件、链接及执行通过 |
| debug 宿主 | 内部 PE 链接、ABI v6 echo 返回 7 | 内部 PE 链接、ABI v6 echo 返回 7 |

Windows 检查 VCToolsInstallDir 或 vswhere 和 WindowsSdkDir 或默认 Kits 路径。列出的是发现的候选版本，不能据此确定实际由构建脚本选用的 SDK。Linux 检查默认 C 编译器与系统头文件搜索路径。自定义安装、交叉工具链及替代库路径可能需要单独核对。Rust 链接探针未应用工作区全部构建配置。正式回归仍用 cargo build --workspace 及双端测试。

这些是已验证环境。最低系统、最低 SDK、独立 Linux、干净机器安装与非默认动态库依赖均未确定。示例不需要网络、凭据、录音或桌面权限。设备、WebView、第三方原生包及可选宿主功能需另验。更多版本和目标限制见 [R03](../tests/scope/OS0-R03-codex.md)。
