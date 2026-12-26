# L45 · IDE 发行输入和离线依赖

A 在工作树根用 Python 3.11+ 运行 `python -B tools/release/ide_inventory.py > target/L45.json`，与[逐项记录](../../tools/release/ide-inventory.json)作 JSON 比较。只读 git 跟踪的源码、清单与构建脚本，不读用户设置或运行发布应用。inputs_sha256 按排序文件名、零分隔符及 LF 归一后的内容摘要累加。候选行只列编号，包含测试和示例，需按代码上下文判定。

| 检查 | 命令行包 | IDE 与应用 | 独立复核 |
|---|---|---|---|
| 可执行文件 | x、xhost、xtest | 另有 xide | 对照 tools/release/pack.sh 和 ide/dist.sh，验证三件工具任一缺失时的提示 |
| 查找 | 解压后 PATH | ide/src/process.rs 中应用解包目录、XIDE_BIN、可执行文件目录、退回相对名 | 移动到空格及中文目录，清空开发环境，确认不会意外取到另一套工具 |
| 构建 | Git Bash、Node、Cargo、可选 JetBrains、WSL | 当前 dist.sh 指定 MSVC，另编译 ide/Cargo.toml | 逐项核对构建期和运行期，未提供 Linux 桌面等价物 |
| 业务和窗口 | 工具链本体 | 13 项通用直接依赖，其中 6 项为 runtime 路径依赖，另有 Windows 的 webview2-com、windows、windows-sys | 版本由 ide/Cargo.lock 同名包列出，含可能多版本，不按行数推断链接结果 |
| 资源 | 手册、技能、规范与编辑器 | 编译期嵌入提示、技能和网页，应用可附在 IDE 可执行文件尾部 | 核对 include 宏、临时目录、环境变量、代理传递和平台库，禁止提交用户值 |

初扫构建工具 60 行、嵌入资源 35、环境 30、固定路径候选 27、原生接口 49、工具查找 20。运行入口见 ide/src/main.rs，非 Windows 分支只打印提示。未验二进制加载闭包、应用实机离线运行、干净机器和回退，待 R29、L28 后由 L29 复查。

## L29 新增工作区

自 908b6a1 的输入起一并核对 ide/controller、ide/recovery 和 ide/desktop。
两份 Cargo.toml 只配对同目录 Cargo.lock，先核实根包直接依赖再列同名版本。
xstudio 共 12 项直接依赖，其中 x_keys、x_mic、x_pdf、x_shell 为本地路径。
桌面打包脚本提及 x、xhost、xtest、xstudio。清单只记录脚本引用，不表示已经完成打包。
主控 6 份、恢复 5 份、原 IDE 11 份 X 源码。只将 git 跟踪的 x.lock 计为随包输入。

A 在各端对同一提交比较完整 JSON。WSL 若无法识别 Windows worktree 的盘符，
用本次进程的 GIT_DIR 和 GIT_WORK_TREE 指向对应索引和 Linux 工作树，不要改全局配置。
没有 .git 的测试副本不能单独作清单证据。另核对 .cmd 和 .ps1 中的构建工具和环境候选行。

## [A] 第七批 X29 联合输入

仅适用于语言分支 74c83ed 的输入。Windows 以该提交独立索引扫描，WSL 使用
`git -c core.autocrlf=false archive --format=zip 74c83ed -- ide tools/release`
的 132 个文件重建临时索引。Windows 默认归档会转 CRLF，直接在 WSL 应用 LF
差异时第 15 行不匹配。重新从提交导出 LF 后，双端整份清单与重扫结果一致。

主控 7、恢复 5、应用 11 份 X 源。主控锁文件随包，桌面直接依赖增加
x_runtime，程序引用增加 x-dictate。inputs_sha256 为
`b760b19a7dcf4ba512971567a777fb07fec2f228f6c8e6dc36097d185a8888cd`。
待语言组与 X29 一起集成后再验实际打包。正式分支输入变化时重新扫描。

## [A] 第八批 X29 联合输入

将上节提交换为 eb7ecec，按 LF 导出 134 个文件。使用 200 单第八批差异后，
Windows 与 WSL 两个独立索引分别重扫完整 JSON，均一致。输入摘要为
`ebba75edcda72f215db533a9deb372381678bc00bea4cbf6e9e9deeb8945ff30`。
主控 7、恢复 6、应用 11 份 X 源，依赖和程序名单不变。IDE 仅验 Windows。
WSL 复验扫描器，不打包 Linux 桌面 IDE。

## [A] L29 第九批清单及后台通知

第九批固定 d677d45。沿用 134 文件双端独立索引流程，仅 inputs_sha256 变为
`b5313aef3124d534c3d99e7c55836c5976eda5137df941cf5bf580b2c73f41aa`。
原扫描器完整输出与补丁应用结果一致。不要把后续版本输入与该摘要混用。

将该提交 ide/recovery 独立导出到临时目录，构建 recovery.Archive，与
dde8f39 的 [supervise](../../runtime/core/jobs.md) 联调。使用私有工作与回执目录，
合成程序只向 work/seen 追加一个 x，分别输出 one 和 two 到标准输出和错误。
不访问模型、账号、桌面数据或外部服务。两端均用通用监督示例，未启动 IDE。

1. prepare 后固定 lease，route 绑定合成的项目、会话、提供方及模型。改会话返回
   false，初次 take_notice 为 waiting。begin 后停读 1.2 秒，再次 prepare
   得到同一 lease 和完成序号 5。重复 begin 返回 false，seen 内容只有一个 x。
2. WSL 逐次 advance 保存 5 条连续事件，每条核对完整 lease，回读双路内容。
   每次文件与目录均已同步。终态才得到 ready。错模型返回 changed，首次领取
   claimed，未入账重领 review。合成接收端写入完整通知并刷新后，accept_notice
   返回 true，再领取为 delivered。未执行监督端 confirm，未模拟进程重启后的去重。
3. Windows 首次 advance 失败时保留 files.publish 的原始证据。普通权限 Win32 5
   的 file_synced 和 visible 为真，directory_synced 为假，snapshot 读回序号 1。
   沙箱 Win32 6 的 file_synced 为真，visible 和 directory_synced 为假，序号 0。
   两种环境下错模型均返回 changed，原接收方仍为 waiting。停止推进，不能把
   内容可见当作目录持久化。不得提权、自动确认、改号重发或清除未决业务回执。
   以上错误码只记录本机观察，其他机器须按实际结果判断。

### [A] R29 0e93772 候选重启联调

使用同一 d677d45 镜像和独立构建的监督程序，首次用 create-keep，后续只用
recover-keep。两端 route 后 save 成功。原进程存活时第二个恢复进程均拒绝，
退出码 1，报告 keep 目录正在使用。每次关闭代理标准输入并等到进程退出后，
再启动新代理。prepare 后匹配原 lease，route 复核原接收方。

- WSL 在 claimed 后显式 save，重启后重领得到 review。接收方先保存完整
  合成通知，再执行 accept_notice 和 save。第二次重启后查询得到 delivered。
- 普通 Windows 仍是 Win32 5，回执文件可见但目录未同步。重启后回读序号 1，
  领取仍 waiting，重复 begin 返回 false。未确认或补发。
- 两端 seen 均为单个 x。未验证突然断电、回滚旧文件、授权撤销后的恢复或
  实际桌面交付。候选实验没有修改正式运行时。

### [A] L39 常驻监督查询成本

基线 bcea932 的调试构建。按 runtime/core/jobs.md 的普通 create 模式启动
supervise，独立目录、本地管道、合成任务。仅 prepare，保持 reserved 和序号 0。
不调用 begin。每类预热 20 次，再串行计时，每次从 Python 构造或写入请求到
解析并检查响应为止。heartbeat 需返回 age_ms，snapshot 的 progress 每次
与首次登记完整相同。两端没有启动任务，代理关闭输入后正常退出。

| 环境 | 操作 | 样本 | p50 µs | p95 µs | p99 µs | 最大 µs |
|---|---|---:|---:|---:|---:|---:|
| Windows | heartbeat | 10000 | 18.900 | 27.500 | 42.100 | 226.300 |
| Windows | snapshot | 1000 | 868.300 | 1105.900 | 1446.000 | 1760.700 |
| WSL | heartbeat | 10000 | 36.461 | 60.652 | 80.999 | 244.558 |
| WSL | snapshot | 1000 | 714.718 | 891.484 | 1006.595 | 1404.121 |

最近秩，含管道、编解码、调用与调度开销，Windows 同时有回归负载。
只反映这一版查询路径。未计入首次启动、任务执行或通知保存，不能当作长期生命周期压力。
