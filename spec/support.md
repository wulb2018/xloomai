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
| 源码构建参考环境 | Windows 11、Rust MSVC 1.95.0、MSVC 14.44，SDK 与 UCRT 见探测记录 | WSL2、Rust 1.100.1、cc 15.2、glibc 2.43、OpenSSL 3.5.5 | 最低 Rust、系统、SDK、动态库版本均未确定 |
| 普通 X 包 | x 编译、xhost 织入、xtest 测试 | 同左，在 WSL 验证 | 独立 Linux、干净机器、真实无桌面系统待复验 |
| 宿主桥接 | 文件、程序、网络等逐项绑定提供方 | 同一接口仍需 Linux 提供方和放行 | 不从目标名推断桌面、媒体、设备或凭据可用 |
| 受信系统包 | x abi 按目标核对 C 布局，库清单另验 | 同左，long 等宽度随目标变化 | 声明检查与绑定计划不会自动加载库。x native 的裸机描述不提供通用驱动环境 |

仅承诺表中已验条件下的对应路径。最低可用配置按所需命令和提供方分别检查。普通应用不得直接获得宿主指针或跨线程共享可写状态，出站请求仍经宿主按调用方放行。额外 Rust 入口和成员的双目标编译见[平台补验](../tests/scope/OS0-L04-L39-linux.md)，不推导 X 已实现同名 API。
