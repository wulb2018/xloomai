# L37、L38 工具链前置条件

2026-12-26，基线 0f82b27。在 PATH 含本机 rustc 的终端执行
`python -B tools/os8/targets.py`（WSL 用 python3）。只查本机工具和文件，不安装目标、
不获取签名凭据、不修改启动策略、不加载驱动。

- Windows x64 rustc 1.95.0、WSL x86_64 rustc 1.100.1 均列出
  x86_64-unknown-none、aarch64-unknown-none、thumbv7em-none-eabi、
  riscv64imac-unknown-none-elf，本机 sysroot 未见对应 libcore。
  当前 PATH 可找到 objdump 和 readelf，未找到四种 QEMU 系统模拟器、GDB、LLDB、
  ld.lld、Clang 和 bindgen。不能据此判断其他安装路径。
- Windows Kits/10 有 22621、26100 的 x64 signtool，指定位置未见 km/ntddk.h、
  x64 ntoskrnl.lib、Inf2Cat 和 kd。工具存在不代表具备可用签名。
- WSL 内核 6.18.33.2-microsoft-standard-WSL2。匹配版本的 build 目录下
  没有 Makefile、生成头、Module.symvers、scripts/sign-file、Rust 内核源码入口或
  vmlinux，配置未知。无法据此判断目标内核的 Rust、模块签名或调试设置。

待 X37/R37 指定 ABI、提供目标与模拟器后核验入口、映射、符号、无堆链接及故障恢复。
待 X38/R38、匹配的开发包、授权签名流程与独立可回滚虚拟机后才验装载、事件、卸载和失败恢复。
