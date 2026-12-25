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
