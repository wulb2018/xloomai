# X 的构建与运行环境

## 1　先查安装目录

运行 `x doctor`。加 `--json` 获取版本 1 的单个对象。编译目标 target 只取 x86_64-pc-windows-msvc、x86_64-unknown-linux-gnu 或 null。它描述正在执行的编译器。宿主 xhost 和测试器 xtest 各自检查，executed 固定为 false。只读当前 x 所在目录的同名工具，Windows 带 .exe。按系统规则跟随链接，请在可信本地安装目录运行。不会从 PATH 补找、运行候选文件或授予权限。

| 状态 | 如何处理 |
| --- | --- |
| header_match | PE32+ AMD64 可执行标志或 ELF64 小端 x86-64 目标头符合初筛。继续核对来源和实跑 |
| missing、not_file | 补齐对应文件，检查链接目标。x run 需要 xhost，x test 需要 xtest |
| unreadable、no_execute_bit | 查读取权限或 Linux 文件执行位。有执行位仍可能被权限或挂载设置拒绝 |
| truncated、header_mismatch | 头部读取不足或格式不匹配。重新核对包和平台 |
| unknown_directory、unsupported_target | 当前程序目录不可用或目标未列入检查范围 |

两项均为 header_match 退出 0，有任一缺口退出 1，多余参数退出 2。只读有限头字段，不能识别所有损坏、同架构替换、共享库、错误 libc 或 ABI。不要用这个结果代替签名验证。只装编译器仍可做静态检查。确认来源后，用 [构建探测](../runtime/environment.md)的 --host-only 模式编译并调用临时 echo，再对可信项目运行 x test。

## 2　支持声明

| 层次 | Windows x64 | Linux x86_64 GNU | 仍待证明 |
| --- | --- | --- | --- |
| 源码构建参考环境 | Windows 11、Rust MSVC 1.95.0、MSVC 14.44，SDK 与 UCRT 见探测记录 | WSL2、Rust 1.100.1、cc 15.2、glibc 2.43、OpenSSL 3.5.5 | 最低 Rust、SDK 版本未确定，安装包的最低系统见 2.1 |
| 普通 X 包 | x 编译、xhost 织入、xtest 测试 | 已在 WSL2 和独立 Ubuntu 26.04.1 桌面虚拟机验证三工具 | 无桌面主机只验过专用客户端，最低兼容版本未确定 |
| 宿主桥接 | 文件、程序、网络等逐项绑定提供方 | 同一接口仍需 Linux 提供方和放行 | 不从目标名推断桌面、媒体、设备或凭据可用 |
| 受信系统包 | x abi 按目标核对 C 布局，库清单另验 | 同左，long 等宽度随目标变化 | 声明检查与绑定计划不会自动加载库。x native 的裸机描述不提供通用驱动环境 |

仅承诺表中已验条件下的对应路径。最低可用配置按所需命令和提供方分别检查。普通应用不得直接获得宿主指针或跨线程共享可写状态，出站请求仍经宿主按调用方放行。额外 Rust 入口和成员的双目标编译见[平台补验](../tests/scope/OS0-L04-L39-linux.md)，不推导 X 已实现同名 API。

### 2.1　安装包的最低要求

从 0.1.0-beta.1 之后的版本起：

| 系统 | 最低要求 | 怎样保证 |
| --- | --- | --- |
| Windows x64 | Windows 10 1809（内部版本 17763）、Windows Server 2019 | 程序启动就要用 1809 才有的伪控制台接口。实测过的是 Windows 11 |
| Linux x86_64 | 内核 4.18、glibc 2.28。不支持 musl | 在 glibc 2.28 的系统里编译，打包时核对每个程序需要的版本和动态库 |

Linux 安装包把 OpenSSL 编进了程序，不需要系统的 `libssl`。根证书仍然用系统的，也可以用 `SSL_CERT_FILE`、`SSL_CERT_DIR` 指定。从源码自己编译时，用的是编译环境里的 glibc 和 OpenSSL，最低要求跟着那台电脑走。

Linux 上有几个功能要更新的内核，内核太旧时只有它们失败：交互式终端会话、系统钥匙串、窗口提供方要 5.11；经同意后运行指定程序要 5.8。

## 3 如何判断现成包能否运行

Linux x86_64 GNU 下对每个可执行文件运行 `readelf -WdV 文件名`。查看 NEEDED、Version needs 和 Flags。不要只取版本字符串的最大值。再用 `readelf -W --dyn-syms 文件名` 交叉核对导入项。

2026-12-26 WSL 调试构建 fcfb295 的 x、xhost、xtest 均要求 GLIBC_2.34。三者的 GLIBC_2.39 版本项及对应的 pidfd_spawnp、pidfd_getpid 都标为 WEAK。xhost、xtest 还直接依赖 libssl.so.3 和 libcrypto.so.3，要求 OPENSSL_3.0.0。x 没有这两项直接依赖。缺少必需版本时请更换匹配的包或在目标环境重新构建。仅满足这些条目仍需检查传递依赖、动态加载的提供方并实际运行。其他构建要重新取证。

[独立无桌面环境](../tests/scope/OS0-L04-L39-linux.md)是 Ubuntu 26.04.1 x86_64、glibc 2.43。该机运行了 WSL 构建的专用客户端和 network.Probe 镜像，与 Windows 做了[双向 TLS 验证](../tests/scope/OS4-L18-pair-linux.md)。连接经 SSH 转发到回环监听。没有在该机编译源码、运行完整命令行工具链或验证桌面依赖。

2026-12-28，独立 Hyper-V 虚拟机使用 Ubuntu 26.04.1 LTS 桌面版、内核 7.0.0-30-generic、x86_64、glibc 2.43。虚拟机没有网卡。普通账户从只读光盘将 8d846b7 优化包解到临时空目录，用 Python 3.14.4 运行下节检查。三工具通过，另验了标准库对路径和非文本字节的处理。独立应用通过六个参数的传递检查，缺登记、缺私有库时按预期失败。正常更新后回退和在 Staged、Activated 两个阶段中断后恢复，均回到 v1 并保留工作目录标记。

本轮验证预编译工具和样本在上述环境中的运行。没有在来宾中构建 Rust 源码、验证 Linux 桌面 IDE 或模拟整机断电。其他发行版、无桌面整套工具链和更低的依赖版本仍须单独验证。

## 4　离线验收三件套

在可信 Windows x64 或 Linux x86_64 GNU 安装目录旁放一份 [offline.py](../tests/runner/offline.py)，用 Python 3.9 或更新版本运行 `python -B offline.py 工具目录`。目录中需有同批的 x、xhost、xtest 普通文件，Windows 带 .exe。脚本独立运行，无需仓库和 Rust。它会执行指定目录中的程序，应先核对包的来源与摘要。

脚本先记录三个程序的 SHA256，再用 x doctor 检查头部。子进程使用临时工作目录，PATH 仅含指定工具目录，移除 X_ 开头的环境变量。脚本离线编译一条线，调用 xhost 取回 7，再让 x test 通过 xtest 执行一正一反两个断言。第二个断言故意失败，须报第 5 行 expect 且没有跳过项。最后复核程序摘要。整轮成功退出 0 并输出一行 JSON，ok 为 true。失败时查看 stage。doctor.executed 描述头部检查本身。

本检查不隔离网络或系统权限。报告中的平台与 libc 来自 Python 环境，不能推断其他主机、最低兼容版本或整套桌面能力。验收时另记构建提交和运行环境类型。
