# 运行时交付数据（阶段复核）

2026-12-27，Windows x64 与 Ubuntu WSL x86_64。初测基线 fac9e2e，第 7 节补至 77625c5。R29 最终集成及 R38 部分生命周期仍待验。以下数据可用于复核当前构建，不能据此签收 OS9。

## 1　应用可用范围

[34 项明细](coverage.md)逐项列出宿主提供方、授权、清理、兼容性及缺项。各能力按调用时实际装载的部署组件区分。

| 已运行路径 | Windows | Ubuntu WSL | 未覆盖 |
| --- | --- | --- | --- |
| 文件、终端、子进程和工作目录助手 | 私有目录、隐藏控制台、Job | 私有目录、伪终端、显式进程组 | WSL 不满足原版严格进程隔离 |
| 快照和升级 | 单写者锁、双槽回退 | 单写者锁、双槽回退 | 真服务、断电和生产签名 |
| 桌面、配置和引擎 | 隐藏 WinForms、WebView2、D3D12 | 隔离 GTK、WebKitGTK、软件 Vulkan | 整套 IDE 迁移与实机设备 |
| 受信系统目标 | MSVC ABI、PE | SysV ABI、ELF | 普通应用无权自行装载原生代码 |
| 无宿主与计数模型 | ELF 和 COFF 模拟，另有独立 Windows 来宾 KMDF 合成设备 | ELF 模拟 | 物理中断、同实例电源重入、Linux 内核目标 |

## 2　新增接口的实际改动

| 接入路径 | 工具产出 | 手写与复核工作 |
| --- | --- | --- |
| [同步 C 适配](core/native/README.md) | X 声明、XIR、布局断言、C 与 Rust 适配器 | 提供合同与真实头，补特定 C 包装，嵌入端链接、核权和收回，调用方写 X |
| 异步回调和原生资源 | [反向导出](core/native/reverse.md)的签名与头可核对 | 线程归属、停产、回收和运行时能力边界仍需原生实现 |
| [离线扩展](../spec/extensions/README.md) | X 包和锁解析为镜像 | 值协议可直接用 X 实现。持久化的锁、同步与替换由单独的 Rust 宿主提供 |
| [原生目标](../compiler/codegen/native/README.md) | 检查后的调用序列转换为 Rust、C 声明、库和程序 | Python 构建工具、Rust 支撑层、目标链接器与分配器提供方都要独立审核 |

### 同步样本的生成比例

按 [demo.py](core/native/demo.py) 将 functions.json 与 sum.json 的函数合并。运行 generate.py，目标分别为 x86_64-pc-windows-msvc 和 x86_64-unknown-linux-gnu，模块 sample，头 sample.h。取追加 caller.x.in **之前**的输出，文本统一 CRLF 为 LF 后数 UTF-8 字节，包含注释和空白。

| 计数对象 | Windows 字节 | WSL 字节 |
| --- | ---: | ---: |
| 生成 adapter.c | 6077 | 6067 |
| 生成 adapter.rs | 1601 | 1599 |
| 生成 adapter.xir | 451 | 452 |
| 生成 sample.x | 1091 | 1094 |
| 手写 sample.c、sample.h、main.rs、caller.x.in | 2376 | 2376 |
| 生成字节 / 上述全部字节 | 9220 / 11596（79.51%） | 9212 / 11588（79.50%） |

分母仅含两个函数的接入样本。手写四文件分别为 360、88、1439、489 字节。未计入输入 JSON、既有 C 库、构建脚本、生成器、共用宿主、依赖和编译产物。不能按该数字推算整库手写比例、性能或开发成本。

## 3　产物及其依赖

本批本地调试产物和专项构建按文件分别统计，非同一发行包。Windows PE 经 objdump -p 读取 DLL Name，按忽略大小写的名称去重，保留 API Set 条目。ELF 经 readelf -d 取 NEEDED 名称去重。列出 SHA-256 前 12 个十六进制字符仅供区分现场文件。静态内容、运行中动态装载、外部程序和设备驱动不在直接导入数中。

| 产物 | Windows 个数与摘要前缀 | Ubuntu 个数与摘要前缀 |
| --- | --- | --- |
| x | 10 · 2187e150a287 | 3 · 5d3fff4a739d |
| xhost | 22 · 0f3ec9c4296c | 6 · fd56dc83d7c5 |
| snapshot | 21 · af77478241d3 | 6 · e3f2bcc0bf49 |
| present | 26 · ed7e066f43eb | 6 · 4d48363413ef |
| threads.x 动态库 | 5 · 1b9876d45537 | 3 · 9052dcd34b8b |
| arena.x 无宿主 entry.elf，储区 4096 | 0 · b38cc09595b6 | 0 · a2d465aea092 |
| x-dictate（d396759 补测） | 14 · 60b3a0c33e7b | 3 · a30968b0ab4c |

[独立听写](mic/VOICE.md)由手写 Rust 监督进程和传递 WAV，宿主显式注册。Windows 直接导入包括 COM、Shell 辅助库、VC 和 CRT，另需已安装的 SAPI 引擎与对应语言。Ubuntu 构建的同名程序仅返回不支持，本地识别需另配兼容程序。该项不计入原有六类产物的批次或同步 C 适配的生成比例。

- x 与 xhost 仍含项目手写 Rust。Windows 可见系统 DLL、VC 运行库和 CRT 接口，Linux 的 x 导入加载器、libc 和 libgcc_s，xhost 另有 libm、libssl 和 libcrypto。snapshot、present 在 Linux 也有这六项。离线进程链接了网络相关库不等于给应用放行网络。
- 可选图形入口还依赖 wgpu、winit、平台显示和设备驱动。桌面依赖见 [GUI](core/desktop/GUI.md) 与 [Web](core/desktop/Web.md)。启动和切换策略见[双槽启动器](core/LAUNCHER.md)。IDE 产品依赖应按[发行清单](../tools/release/ide-inventory.json)重新核对。
- 发行批次 L27-f0ad143 的依赖证据另外保存在 [Windows](../tools/release/dependencies-windows.json) 和 [Linux](../tools/release/dependencies-linux.json)。正式交付还需固定同一批签名、工件、来源和版本，不能混用上表的调试摘要。
- 当前没有 X 编译器自举证明。重建编译器和普通运行时仍需 Rust 工具链。运行已构建程序与安装编译器是两项条件。无宿主示例的目标映像不需要 Rust 库，构建机仍使用 Rust 实现的 x 检查器。

## 4　故障复验与结项条件

[负载与恢复](coverage.md#负载与恢复)记录事件、读写、工作目录和双槽升级的压力结果。[场景与服务](core/ENGINE.md)区分资源回退、换线授权和未声明监听拒绝。[无宿主](../compiler/codegen/native/bare/README.md)记录分配失败和合成异常。签收前还需 X29 最终入口的真实联调、R38 第 7 节所列缺项、独立平台结果和最低支持系统对照。

R29 在 Windows 和 Ubuntu WSL 以虚拟音频复核独立进程。替身不读管道且派生同组子进程，300 毫秒工作时限、主动取消、Listener 250 毫秒工具时限与撤权分别结束调用。检查两级进程退出和重新授权后的下一轮成功。Windows 使用本地合成中文，经虚拟采集和实际 x-dictate 取得完整文本。未使用真实麦克风。Linux 替身只验证协议和回收。旧进程内入口、脱离进程组的程序以及整个桌面产品不在这项证明内。

## 5　R29 联调补测

48d3d39 包含 a97a4d0 的业务通知协议。以同一源码运行 `cargo build --offline --workspace` 和 `cargo build --offline -p x_agent --example supervise`。沿用第 3 节的直接导入和摘要计数口径。

| 产物 | Windows x64 | Ubuntu WSL x86_64 | 另需核对 |
| --- | --- | --- | --- |
| supervise | 21 · 5fdf84717bfc | 6 · e344c83bab9e | 可信代理、私有状态和被批准的任务程序 |
| xhost | 22 · eee11835dfa6 | 6 · 68454ffbe54e | 实际应用镜像、资源和加载时授权 |
| x-dictate | 14 · 60b3a0c33e7b | 3 · a30968b0ab4c | Windows SAPI 与语言包，Linux 要另配兼容引擎 |

两端的 supervise 和 xhost 都使用系统加载器、系统库和 Rust 编译产物。Windows 后者多导入 ncrypt.dll，二者均依赖 VC 运行库。Ubuntu 二者直接导入加载器、libc、libm、libgcc_s、libssl.so.3 和 libcrypto.so.3。未配置编译器的干净系统和生产签名发行批次仍待独立复查。

**新增入口的实现成本。** 同第 2 节统一换行后，常驻代理、目录审批、预览路由、识别进程监督及听写工作程序五个手写 Rust 文件分别为 5725、11854、4277、4608、662 字节，共 27126 字节。这五个文件的生成源码占比为零。业务端 archive.x、permissions.x 分别为 23529、9351 字节。这里只统计列出的独立文件，未计入既有模块中的局部修改、共享能力和依赖，不能据此推算整套 IDE 的语言比例。

- [常驻代理](core/jobs.md)沿用旧模式，独占模式拒绝缺失或损坏的历史。前端离线期间继续收取双路输出。保存后强退恢复依次验证原路由、review 和 delivered。Windows 发布可见但目录刷新失败时不得自动确认。
- [预览路由](agent/preview.md)验证真实 xhost 的调用和迟到回复隔离。未证明桌面页面已接入。实际页面的来源核验、导航和存储隔离仍由可信窗口负责。
- [重新放行](core/consent.md)验证只读目录实体，更换同名对象、变更范围和撤销均被拒绝。持久化账本和本地审批不是跨文件事务，无法据此声称抵抗旧副本回滚。

## 6　R29 分权复核

基线 9b0f9c2。按第 2 节换行口径，[审批账本](core/src/consent.rs)、[通用范围](core/src/consent/scoped.rs)、[连接器](core/src/consent/scoped/connector.rs)、[前台执行](core/src/consent/scoped/launch.rs)、[单文件](core/src/consent/scoped/leaf.rs) 五个手写 Rust 文件分别为 12598、9260、2971、7205、5045 字节，合计 37079 字节，生成源码占比为零。首项是上一节已统计文件的新版本，不得重复累加。同期 permissions.x 为 9803 字节。与 9f10b2d 对照，运行时和文件库的 Cargo 清单、工作区锁文件不变。此项只复核源码依赖，发行包仍须同批验收。

- Windows 和 Ubuntu WSL 都使用真实 Permissions 镜像与本地临时目录，复核重开、版本变化、旧批准拒绝、超期、撤销和排空。已审核程序换成同名同内容的新对象时拒绝，原对象内容变化也拒绝。Linux 只执行封存的原生快照。
- 同一 X 调用方在收窄目录授权前能重复枚举并查询子目录。收窄后只允许一次根枚举。读内容、改写已有对象、独占新建均须独立批准。写入失败可能已部分生效。
- 单工具仅以假会话验证声明变化、凭据代、敏感请求及取消。桌面实际接线、真实网络审批、系统签名环境和断电恢复均未纳入此轮结论。

## 7　目录授权、桌面与隔离环境补证

2026-12-27，基线 77625c5。以第 6 节五个文件加 [tree.rs](core/src/consent/scoped/leaf/tree.rs) 为边界，两端按 LF 统计为 48380 字节，均为手写 Rust。相对 9b0f9c2，scoped.rs 增 326、leaf.rs 增 4233、tree.rs 新增 6742，合计净增 11301 字节。另有文件库 objects/mod.rs 增 10 行固定子目录句柄，未计入六文件。用 `git diff --numstat 9b0f9c2 77625c5 -- runtime/core/src/consent runtime/files/src runtime/core/Cargo.toml runtime/files/Cargo.toml Cargo.lock` 复查，所列清单和锁文件无变化。

沿用第 3 节统计方式。常规工作区构建后运行 `cargo build --locked --offline -p x_agent --example supervise --example notebook`。下表为直接导入数、文件字节数、SHA-256 前 12 位。两端调试信息设置不同，大小仅用于识别本批文件。

| 入口 | Windows x64 | Ubuntu WSL x86_64 |
| --- | --- | --- |
| xhost | 22 · 13352448 · 9807e702d590 | 6 · 27844328 · 12b50b727a62 |
| supervise | 21 · 13923840 · c874b4762a09 | 6 · 24644872 · 7024e802cf35 |
| notebook | 21 · 13856768 · a5ec22086267 | 6 · 24532424 · 4f84ed3bda9c |

Windows 三者排除 API Set 后的直接 DLL 名在本机 System32 均可找到。Ubuntu 三者直接库与第 5 节相同。用 readelf -WV 按版本号复查，三者最高非弱 GLIBC 引用均为 2.34，2.39 带 WEAK 标记。未据此确定最低系统版本。Notebook 的 GTK 提供方还需 Python、GI、GTK 与显示环境。

- [文件审批](core/consent.md) 在双端复核已有文件写前备份、碰撞拒绝、嵌套目录读写分权、拒绝越界和撤销排空。写入中断可留完整备份，原件可能部分改变。产品的审批提示、恢复选择和敏感策略仍需单独核验。
- GTK 3 在 Xvfb 双窗加标题栏，1 倍和 2 倍各跑一轮。内容区两次从放大缩至 540×360，末次稳定在 740×500，重复请求未重复上报，两窗分别关闭。该结果未覆盖真实桌面跨屏。
- [KMDF](../compiler/codegen/native/events/kmdf/README.md) 采用 Linux 组 214 回单的专用断网 Windows 来宾记录。原版六轮各十次累计 55，排空无挂起，故障版两次在 D0 前失败且未计数，均验证对象销毁和恢复后正常运行。PnP 重启有卸载，未证明同实例重入。217 回单补证 Observe 在另一次断网 Windows 来宾验收中命中首代在途停止、主动迟到拒绝、同实例第二次 D0 进入和最终回收。未验证生产签名。[Linux 模块](../compiler/codegen/native/events/linux/README.md) 另按 218 单在专用来宾验收。
