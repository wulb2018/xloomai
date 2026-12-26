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
