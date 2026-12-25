# OS0 · 网络地址和本机回环（156）

2026-12-25，C13，关联 C03、C12、C17。[声明清单](net-api.json) 使用同一 Rust 1.100.1 对两个 x86_64 目标做元数据编译。[Windows 结果](loopback-windows.json) 来自本机 MSVC 1.95.0，[WSL 结果](loopback-linux.json) 来自 Linux GNU 1.100.1。两端分别自连，版本差异也可能影响 ErrorKind。未验证外网、DNS、跨机、独立 Linux、X 的授权或运行时。

## 同版入口

[提取工具](net_api.py) 复用 132 的归档摘要、目标 cfg 及编译检查，对 11 页本地 rustdoc 的直接条目逐页核对标识符和弃用标记。以下稳定数含已弃用项。两目标的稳定引用集合相同。

| std::net 页 | Windows 编译 | Linux 编译 | 实验未编译 | 其中已弃用（稳定） |
|---|---:|---:|---:|---:|
| IpAddr | 8 | 8 | 6 | 0 |
| Ipv4Addr | 18 | 18 | 6 | 0 |
| Ipv6Addr | 18 | 18 | 9 | 0 |
| SocketAddr | 9 | 9 | 2 | 0 |
| SocketAddrV4 | 5 | 5 | 1 | 0 |
| SocketAddrV6 | 9 | 9 | 1 | 0 |
| TcpListener | 11 | 11 | 1 | 2 |
| TcpStream | 17 | 17 | 4 | 0 |
| UdpSocket | 31 | 31 | 0 | 0 |
| Shutdown | 3 | 3 | 0 | 0 |
| ToSocketAddrs | 2 | 2 | 0 | 0 |
| 合计 | 131 | 131 | 30 | 2 |

稳定项包括 115 个自身方法、7 个关联常量、7 个枚举变体、一个 trait 必需方法和一个关联类型。TcpListener 的 `only_v6`、`set_only_v6` 自 1.16.0 起弃用，只编译引用。`unchecked` 逐项列出实验项，本轮没有状态不明的条目。`checked` 记录目标，`executed` 为空，运行样本独立记录。各页类型名不重复计数。ToSocketAddrs 仅用 SocketAddr 实例核对 Iter 和 to_socket_addrs，泛型地址参数也选 SocketAddr。未穷举泛型实例、其他页面、自动或 blanket 实现、Read/Write、FromStr、Display 等 trait 实现。部分实现仅用于以下样本。

## 运行观察与 X 侧建议

[驱动](loopback.py) 编译[独立 Rust 程序](loopback.rs)并跑两次，`runs` 保留两份结果。本次两端均 `observations_equal=true`，IPv4、IPv6 都完成。IP 和套接字地址只按数字字面量在内存解析。`::ffff:127.0.0.1` 保留 IPv6 类别，映射标记为真，直接判断回环为假，显式 canonical 后得到 IPv4 的 `127.0.0.1`。映射地址没有用于通信。建议 X 同时保留输入地址族、规范化结果和判定依据，授权时明确映射规则。

| 本轮观察（两种地址族一致） | Windows | WSL |
|---|---|---|
| TCP、UDP 非阻塞无数据 | WouldBlock，winsock 10035 | WouldBlock，errno 11 |
| TCP、UDP 阻塞且设置有限读取时限，无数据 | TimedOut，winsock 10060 | WouldBlock，errno 11 |
| UDP 发 8 字节，接收容量 3 | Uncategorized，winsock 10040，未读取出错缓冲 | 成功读出前缀 `[4,0,254]` |
| 再接收下一条 UDP 消息 | `[10]` | `[10]` |

- TCP 先发送 3 字节，在读取完这部分之前不发送后缀。空缓冲读为 0，随后容量 16 的首次读取短于容量，按实际数量拼接，收齐 `[65,0,255,128,90]`。客户端仅关闭写方向，服务端读尽后用非空缓冲读到 0，仍能反向写 `[0,254]`。服务端再关闭写方向，客户端收到回复后也读到 EOF。建议 X 分开记录请求量、完成量、读尽和两个方向的状态。
- UDP 先连发两条，接收时边界各自保留。非空缓冲收到空数据报，下一条 `[3]` 仍可读。空消息不触发 EOF。大报文之后两端均未读到残余部分。只有发送方已知长度才足以在这个 WSL 样本中证明截断。普通 recv 刚好填满缓冲时，X 应允许完整性未知。出错时不能把缓冲内容当作已成功交付。
- 沿用 [150](ERRORS.md) 的来源、操作、可移植类别、原始域和码。实际 socket 错误有系统码时标为 present，无码时保留 absent 和未知来源判定。建议 X 保留阻塞方式、等待策略和截止证据。仅凭 errno 11 无法区分上述两种场景，也不能据此推断具体等待时长。

## 离线复现

工作树根目录，Python 3.11+、本机编译器和链接器。预备 target 目录、126 的本地 Windows 标准库归档及 WSL 1.100.1 rustdoc。无需下载。以下命令使用 PowerShell 7 和 WSL Bash。

```powershell
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B tools/os0/loopback.py $rustc > target/156-win.json
if ($LASTEXITCODE) { throw 'loopback' }
```

```bash
source ~/.cargo/env
python3 -W error -B tools/os0/net_api.py target/os0-win-std.tar.xz > target/156-api.json &&
git diff --no-index --ignore-space-at-eol tools/os0/net-api.json target/156-api.json
python3 -B tools/os0/loopback.py "$(rustup which rustc)" > target/156-linux.json
```

只绑定 `127.0.0.1:0`、`[::1]:0`，使用系统分配的临时端口。TCP 只连接自身监听端点，核对接受端来源。UDP 两端互连。未使用主机名、通配地址或已有服务。建连、轮询接受及一般读写各限 1 秒，空闲阻塞读取配置 150 ms。每轮探测另限 15 秒，超限由驱动结束并等待子进程，正常返回由 Rust 释放套接字。WSL 若以 root 启动驱动，探测程序由 setpriv 降为 65534 并禁止提权。IPv6 建立失败保留 bind_error 或 stopped 记录，不推定未到达的步骤成功。

跨机复核以地址族、字节重组、正容量 EOF、反向通信和消息边界为准。`first_count`、系统错误分类及数值、截断的具体表现、IPv6 可用性和两轮完全相等与否均按环境记录。端口号、错误文本、耗时不入快照。
