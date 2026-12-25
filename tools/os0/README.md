# OS0 环境基线（123）

2026-12-25，X 基线 `2ff501b`，两端 x86_64、24 个逻辑处理器，CLI 用 debug 构建。以下从仓库根目录运行。探测只需 Python 3.10+ 标准库。使用 PATH 中已配置的本机工具，单条命令最多等 5 秒。请使用可信工具目录。输出 JSON 到标准输出，不记录命令原文、主机名、用户名、路径、环境变量值或总线返回内容。

```powershell
# Windows，PowerShell 7，默认 rustup 目录未进 PATH 时先执行下一行
$env:Path = "$HOME/.cargo/bin;$env:Path"
python tools/os0/probe.py > target/windows.json
wsl.exe --version
wsl.exe bash -lc 'source ~/.cargo/env; python3 tools/os0/probe.py' > target/wsl.json
```

```bash
# Linux，原生和 WSL 通用。第二条仅改变该进程的环境。
python3 tools/os0/probe.py
env -u DISPLAY -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS -u PULSE_SERVER python3 tools/os0/probe.py
pkg-config --exists gtk4 webkitgtk-6.0
pkg-config --exists gtk+-3.0 webkit2gtk-4.1
```

| 快照 | 实测 | 边界 |
|---|---|---|
| [Windows](windows.json) | 10.0.26300，输入桌面可访问，VS C++ 17.14，默认 SDK 头文件 22621、26100 | 未打开窗口，未测 WebView2、音频与服务账户 |
| [WSL](wsl.json) | WSL 2.7.14.0，WSLg 1.0.73.2，Ubuntu 26.04，内核 6.18.33.2，glibc 2.43。X11、Wayland 本地套接字连接成功，D-Bus Ping 成功 | 两组 GTK/WebKit 构建前提均缺失，未编译小窗。OpenSSL 3.5.5 可查。未推断运行库或设备可用 |
| [WSL 清除会话变量](wsl-headless.json) | headless，WSLg 挂载仍在。清除同样变量后运行 `~/.cache/xloom-xloomai-linux/target/debug/x check spec/examples`，30 个文件通过 | 未关闭系统服务，未模拟独立主机、无 systemd 或只读容器 |
| 原生 Linux、容器 | 未测。当前 WSL 未发现本地 Docker 套接字或 Podman | 不能推断其它 Docker 上下文不可用。须在目标系统重复探测 |

`missing` 指当前搜索范围内未发现，`untested` 指工具或条件不足、超时或未探测，`not_applicable` 指平台不适用，`failed` 指命令或连接失败。布尔值只表示对应标记。`pkg_config` 不可用时包状态为未测。`advertised` 只看变量是否非空，`socket_connected` 仅完成本地连接，未做显示协议握手。`headless` 表示进程没有两个显示变量。`native_candidate` 只表示未发现常见 WSL 和容器标记，仍须人工确认实体机、虚拟机、远程会话和桌面。Windows 的 `unavailable` 可能来自权限不足。

## Rust 资料

实际构建分别使用 Windows 1.95.0 和 Linux 1.100.1。两端均有本机目标标准库及 HTML，Windows 另有源码。摘要分别取自当前 sysroot 的 `share/doc/rust/html/std/index.html` 和 `lib/rustlib/src/rust/library/std/src/lib.rs`。`cfg` 是该编译器对指定目标的配置子集，`std` 单独检查目标 rlib。跨目标 cfg 可读不代表能交叉构建。

[固定清单](rust-1.100.1.json)记录官方发布清单和两个目标的文档归档摘要。两份文档只核对发布条目。已下载共用源码，核对 SHA-256 并读取 `std/src/os/{windows,unix,linux}/mod.rs`。可用 WSL 的 1.100.1 对两个目标输出 cfg，与同版源码一起交给语言会话做条件编译和稳定性核查。复核归档无需安装组件。

```powershell
$r = Get-Content -Raw tools/os0/rust-1.100.1.json | ConvertFrom-Json
$a = $r.archives.'rust-src-*'
curl.exe -fSL $r.manifest -o target/os0-manifest.toml
if ((Get-FileHash target/os0-manifest.toml).Hash -ne $r.manifest_sha256) { throw 'manifest' }
curl.exe -fSL $a.url -o target/rust-src-1.100.1.tar.xz
if ((Get-FileHash target/rust-src-1.100.1.tar.xz).Hash -ne $a.sha256) { throw 'source' }
tar -tf target/rust-src-1.100.1.tar.xz | Select-String 'std/src/os/(windows|unix|linux)/mod.rs'
```

注意先建好 `target`。探测脚本本身不下载归档。测试范围见 [OS0](../../tests/scope/OS0-linux.md)。
