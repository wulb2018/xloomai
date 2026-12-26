# 测试员 A 领取清单 · Linux 历史范围和独立主机

按 [测试规则第 2 节](../README.md) 领取下列 [A] 条目。2026-12-26 汇总。
每行链接为该条的完整边界、复跑入口及历史结果。先做 LA01–04，再按缺口复核其余。
云机只做独立主机单允许的项目。其他条目默认在本地 Windows 与 WSL，单列平台跳过。
已有覆盖先记录文件与复跑结果，只补缺失断言。历史开发数据不能代替本轮独立结果。

| 编号 | 范围 | 重点与判据 | 细项 |
|---|---|---|---|
| [A] LA01 | 独立 Linux | 先做云机环境与双向 TLS，再断开自有转发并重连。保留双端退出状态和时限。区分云机、WSL 和模拟环境。 | [OS-Linux-cloud](OS-Linux-cloud-linux.md)、[OS4-L18-pair](OS4-L18-pair-linux.md)、[OS0-L04-L39](OS0-L04-L39-linux.md) |
| [A] LA02 | L27–29、L45 | 核对安装内容、锁文件与直接依赖。无 Rust 机器从空目录起步，升级各阶段分开退出，验证恢复、无重复启动、卸载保留配置。IDE 双窗与后台接续需完整发行包。 | [OS7-L27](OS7-L27-linux.md)、[OS7-L28](OS7-L28-linux.md)、[OS7-L28-launcher](OS7-L28-launcher-linux.md)、[OS7-L45](OS7-L45-linux.md)、[R3-release](R3-release-linux.md) |
| [A] LA03 | L17–21 | 双管道填满、早退、树回收、终端恢复。错身份、半帧、截断、IPv6 和 UDP 边界。助手单独测并存换代，不复用 TLS 结论。PID 复用及异用户仅在可控环境。 | [OS4-L17-L18](OS4-L17-L18-linux.md)、[OS4-L19](OS4-L19-linux.md)、[OS4-L20-L21](OS4-L20-L21-linux.md)、[P2](P2-linux.md) |
| [A] LA04 | L02 与 MCP | 优先回归 F-A-010。仅模拟服务。新旧站点分别覆盖 stop、截止、对端断开与写阻塞，核对先到终态，保留原始错误。 | [OS1-L02](OS1-L02-linux.md)、[I2-162](I2-162-linux.md)、[I2-mcp](I2-mcp-linux.md) |
| [A] LA05 | L01、L05–07、L13、L44 | 文件替换、短读、环境和临时目录隔离。容量边界及取消换代后核对每个请求恰一终态，报告对象回落、吞吐和分位数。 | [OS1-L01-L05](OS1-L01-L05-linux.md)、[OS1-L06](OS1-L06-linux.md)、[OS1-L44-L13](OS1-L44-L13-linux.md)、[111-calls](111-calls-linux.md) |
| [A] LA06 | L08–10、L43 | 比较布局、回调、双实例与错误签名，检查自停和跨线程排空。旧句柄不得串代，最后一次调用后才卸载。 | [OS2-L43](OS2-L43-linux.md)、[OS2-functions-sdk](OS2-functions-sdk-linux.md)、[OS2-168](OS2-168-linux.md)、[OS2-174](OS2-174-linux.md)、[OS2-180](OS2-180-linux.md)、[OS2-integration](OS2-integration-linux.md) |
| [A] LA07 | L11–12 | SQLite 仅内存，核对 NULL、空值、约束错误、忙关闭与回滚。目录改名、丢事件和残包须按平台规则重扫。 | [OS2-186](OS2-186-linux.md)、[OS2-integration](OS2-integration-linux.md) |
| [A] LA08 | L14–16、L42 | 短读写、半关闭、保存发布与覆盖失败，临时文件和游标状态可追溯。分开检查错误码、无系统码、撤权和观察丢失。 | [OS3-streams-objects](OS3-streams-objects-linux.md)、[OS3-L16](OS3-L16-linux.md)、[OS3-L42](OS3-L42-linux.md) |
| [A] LA09 | L22–23、L41 | 先判定桌面能力，再检查无显示、缺引擎与门户拒绝。具备桌面后补输入法、读屏、弹窗、拖放与并发关闭，另一窗应可用。 | [OS5-L41](OS5-L41-linux.md)、[OS5-L22-L23](OS5-L22-L23-linux.md) |
| [A] LA10 | L24–26 | 用合成凭据检查绑定、锁定、日志迁移和回滚。不输出明文。虚拟音源短写、休眠恢复、受保护内容与门户撤销。跳过真实录音。 | [OS6-L24-L26](OS6-L24-L26-linux.md)、[OS6-L24-L26-host](OS6-L24-L26-host-linux.md) |
| [A] LA11 | L30–32 | 授权与诊断隔离、资源上限、虚拟设备忙和断开。区分 CPU 与硬件适配器，核对最小化、栅栏、坏着色器和设备丢失后的回收。 | [OS8-L30-L31](OS8-L30-L31-linux.md)、[OS8-L32](OS8-L32-linux.md) |
| [A] LA12 | L37–38 | 只核对先决条件、工具链和拒绝路径。驱动加载与卸载仅限另行安排的隔离虚拟机，禁止在共享云机测试。 | [OS8-L37-L38](OS8-L37-L38-linux.md) |
| [A] LA13 | L03–04、L39 | 对齐版本与双目标摘要。区分文档、编译、运行证据。加入、删除、重复、属性变化需被差集发现。性能按同负载分路径记录。 | [OS0](OS0-linux.md)、[OS0-OS2-126](OS0-OS2-126-linux.md)、[OS0-132](OS0-132-linux.md)、[OS0-L03](OS0-L03-linux.md)、[OS0-L04-L39](OS0-L04-L39-linux.md) |
| [A] LA14 | 135–156 | 词法样本不得打开。自建目录、子进程和回环核对文件、链接、游标、参数、原始码、半关闭与截止。区分平台差异和统一语义。 | [OS0-135](OS0-135-linux.md)、[OS0-141](OS0-141-linux.md)、[OS0-147](OS0-147-linux.md)、[OS0-150](OS0-150-linux.md)、[OS0-156](OS0-156-linux.md) |
| [A] LA15 | 原生运行 | 先查已有平台跳过项。核对内存生命周期、标准库结果和宿主故障隔离。P1 既有分工保留，故障只用本地隔离子进程。 | [P1](P1-linux.md)、[F2-memory](F2-memory-linux.md)、[T6-std](T6-std-linux.md) |
| [A] LA16 | 开发工具 | 核对索引及位置、跳转定义、引用与实现查询，修改、删除和重载后旧结果不得污染新版本。 | [I1-intellij](I1-intellij-linux.md)、[I2-code](I2-code-linux.md)、[I3-lookup](I3-lookup-linux.md) |
| [A] LA17 | 性能与稳定性 | 冻结输入与版本，分开冷暖运行。保存失败种子、边界规模和峰值，观察崩溃、超时及增长趋势。禁止无界长跑。 | [B1-bench](B1-bench-linux.md)、[V1-fuzz](V1-fuzz-linux.md)、[V2-doubling](V2-doubling-linux.md) |

## 本轮新增复验

以下只覆盖 Linux 组独立对照。基线 6b77ace，命令在工作树根目录执行，WSL 用 python3。
所有原生输入限定本仓库受信示例。Windows 需 x64 MSVC 开发环境。

- [A] LA18 · L33。运行 `python -B tools/os8/native.py`。独立程序与 C 结构大小应一致，
  Windows 16、Linux 24。默认和标量各 24 次工作线程计算，覆盖 I64 边界、空输出和
  4 次模块释放。核对持锁 join 和错误原子存储顺序的拒绝原因。记录直接依赖，
  Windows 5 项、Linux 3 项为本次观察。释放调用成功不证明系统已回收所有页。
- [A] LA19 · L34。先 `cargo build --locked --offline -p x_agent --example snapshot`，
  再 `python -B tools/os8/snapshot.py`。缺包、补丁换版旧锁拒绝，新旧构建脱离源码交替读写。
  四个进程争用同一修订仅一个生效。越界名和写临时文件失败后旧数据不变，恢复后到修订 2。
  另验 127 条普通记录可读。超出一条、路径越界、字段长度错误、重名、截断、
  解压超过 1 MiB、文件超过 2097192 字节均须拒绝，原件不变且不交付部分行。
  Linux 仅对自建写进程以 prlimit 限制文件为 16 字节，确认 SIGXFSZ、残包长度、
  旧版本可重开以及后续成功提交能清除残包。未模拟设备掉电与同步调用内部故障。
- [A] LA20 · L35–36。按 [图形宿主](../../runtime/core/GRAPHICS.md) 离线构建 present，
  运行 `python -B tools/os8/replay.py`。WSL 无硬件时明确追加 `--allow-software`。
  独立构建 Trails 和 Recorder。逐端用当次 60 条输入比较完整世界，检查独立 Replay、
  本地 Simulation 和授权后回环返回值。未声明监听必须被拒。合法、重复序号、再次合法
  分别返回 200、422、200。不得跨端比较来自不同计时输入的图像。

| LA20 离屏单轮 | 后 59 个输入间隔中位数 / P95 / 最大值 μs | 输入每秒 | 顶点峰值字节 / 复用次数 | 排空 μs |
|---|---|---:|---|---:|
| Windows Intel UHD 770 | 19140 / 26517 / 29918 | 49.50 | 6624 / 56 | 69481 |
| WSL llvmpipe | 19261 / 21079 / 24894 | 51.08 | 6624 / 55 | 24358 |

与全量回归并行，仅作观测。输入间隔不代表屏幕帧时。

### [A] LA20 多批次离屏复验

给 replay.py 追加 `--profile`，Windows 需 psutil，WSL 另加 `--allow-software`。
每端连续启动五个独立进程，逐个执行，每进程 600 帧，核对 600 次提交、
输入序号 1–600、排空统计和进程退出。两端同时测，未并行运行全量回归。
每 100 ms 读取子进程峰值工作集或 VmHWM，可能漏掉退出前最后一次增长。
排除每批首个输入，剩余 599 个间隔各自取最近秩 p99，下表给出五批范围。

| 平台 | 每批进程耗时 s | 输入 p99 μs | 进程内存最高样本 B | 顶点复用 / 提交 | 排空 μs |
|---|---|---|---:|---|---|
| UHD 770 D3D12 | 11.943–13.113 | 24020–27948 | 705191936 | 2956 / 3000 | 69499–90658 |
| WSL 软件 Vulkan | 11.328–11.627 | 20300–21245 | 137191424 | 2955 / 3000 | 20612–28293 |

每批顶点数据峰值均为 6624 字节。该场景每帧有顶点，按渲染器的复用记录，
未复用分别为 44、45 次。只计顶点缓冲，不推断全部分配或实际显存。
另用独立 Replay 项目的 pulse 直接依赖复核 60 条输入的完整状态。
批间释放进程不能证明单个长寿进程无泄漏。持续运行和真实设备留给长期验收。

## 已有用例入口和交付

先查 [A 集成测试](../tester_a/tests/) 和 [原 B 目录](../tester_b/)，保留 P1 的 [B] 文件归属。
LA01–04 先查 p2_network_a、os4_jobs_and_workspace_helper_a、os7_release_slots_and_ide_a、
os2_abi_and_mcp_162_a。LA05–14 另查 os0_l03_os1_l02_l06_os2_l43_a、
os0_doctor_os6_r26_os7_os8_r30_r32_a 和同阶段文件。文件名只供定位，不能据此判通过。

[A] 每项报编号、固定提交、平台、用例路径和通过、失败、跳过、缺条件的数量。
按 [发现记录](../tester_a/FINDINGS.md) 格式保留最小复现，注明期望、实际及重跑结果。
单点用例和成套复验分列。不要提交本机登录参数、私钥、用户数据或临时包。
