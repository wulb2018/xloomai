# X

X 是一门面向 AI agent 的系统编程语言：

- **静态强类型**；
- **编译成机器码**，没有虚拟机；
- **原生支持热织入与热拆出**：程序的组成部分（线）在运行中随时织入、拆出、替换，拆出时它做过的一切都会按相反顺序撤销，不留痕迹；
- **能直接控制其他语言写的程序**：对方按约定开放一段内存，X 按声明的布局读写；
- **天生为 agent 设计**：工具说明由类型和文档注释自动生成，修改先出草稿、再凭许可提交，预算按 token 和时间计量。

理论基础是 Cordis 论文（*A Programming Paradigm for Spatiotemporal Composability*）中的可撤销效应、反应式依赖与时空可组合性。

## 名字

| 概念 | 叫法 | 关键字 |
|---|---|---|
| 运行单元 | 线 | `strand` |
| 运行中的整体 | 织体 | — |
| 加载 | 织入 | `weave` |
| 卸载 | 拆出 | `unweave` |
| 热替换 | 换线 | `reweave` |
| 出故障 | 断线 | — |

X 自己就是一台**织机**（loom），而且是为 AI 而造的织机。这就是官网域名 `xloomai.com` 的由来：x + loom + ai。

## 目录

本目录只存放 X 的**正式内容**。讨论记录、设计草案、进度表、实验原型都放在本目录之外。

| 路径 | 内容 | 状态 |
|---|---|---|
| `spec/` | 语言规范：文法 `grammar.md`、模块与名字 `modules.md`、类型 `types.md`、并发 `concurrency.md`、网络 `net.md`、跨机器的接口 `remote.md`、源码格式 `format.md`、语言服务器 `lsp.md`、改自己的项目 `project.md`、中间表示 `xir.md`、诊断 `diagnostics.md`、示例 `examples/`、XIR 示例 `xir-examples/` | 文法 v0.3 草案，模块 v0.2，类型 v0.1，并发 v0.1 草案，XIR v0.1（v0.2 草案） |
| `compiler/syntax/` | 前端：词法、布局检查、语法分析、AST | ✅ M1、G2 |
| `compiler/fmt/` | 格式化器 `x fmt`（`spec/format.md`） | ✅ T1 |
| `compiler/sema/` | 语义：读取 `x.pack` 与依赖（本地路径、按 `x.lock` 锁定的 git 依赖）、模块、`use`、名字解析、类型与效应检查（`spec/types.md`） | ✅ M2 完成 |
| `compiler/xir/` | 中间表示 XIR（`spec/xir.md`）：数据结构、文本格式的读写、校验。Claude 与 Codex 之间的契约 | ✅ X1 |
| `compiler/lower/` | 降级：类型检查过的程序 → XIR | ✅ M3、M7 |
| `compiler/codegen/`、`compiler/link/` | 代码生成（Cranelift）、`.xs` 镜像 | ✅ C1 |
| `compiler/pack/` | 包管理：依赖解析、git 依赖、`x.lock` | ✅ T2 |
| `compiler/lsp/` | 语言服务器 `x lsp`（`spec/lsp.md`） | ✅ I1 |
| `compiler/cli/` | 命令行 `x`，含 `check` / `parse` / `fmt` / `cases` / `xir` / `lower` / `build` / `lsp` / [`abi`](spec/c-abi.md) | ✅ |
| `editors/` | 编辑器插件：VS Code（`editors/vscode/`）；IntelliJ 系列待写 | 🔄 I1 |
| `runtime/` | 运行时：织入 / 拆出、依赖解析、故障隔离；宿主程序 `xhost`、测试宿主 `xtest`。在 Windows 和 Linux x86_64 上运行同一份 `.xs` | ✅ R1、R2、E1、P1 |
| `tests/` | 测试规则、测试范围、测试员的用例目录 | 见 `tests/README.md` |
| `std/` | 标准库（`spec/std.md`）：数学、文本、集合、时间、JSON、网络、测试、升级、改自己的项目 | ✅ 第一批（T3）、`std.json`；`std.fs` 待写 |
| `docs/manual/` | [X 语言手册](docs/manual/README.md)，给人看的，按学习的顺序讲 | ✅ |
| `skills/x-lang/` | [X 语法手册](skills/x-lang/SKILL.md)，给大模型看的，做成 skill。让 AI 写 X 代码时用它；在 Claude Code 里用，把这个目录复制到 `~/.claude/skills/` | ✅ I2 |
| `ide/` | [极简 IDE](ide/README.md)：一个输入框和一个语音按钮，说出想要的应用，由大模型用 X 写出来并运行。单独的 cargo 工作区 | 🔄 I2 |
| `site/` | 官网 xloomai.com | 待写 |

多个 agent 同时开发本仓库，**开工前先读 [AGENTS.md](AGENTS.md)**：里面规定了每个目录归谁、哪些操作不能做。

## 试用

```powershell
cargo build --workspace
cargo run -p x -- check spec/examples
cargo run -p x -- check 某文件.x --json
cargo run -p x -- fmt 某文件.x
cargo run -p x -- fmt --check spec/examples
cargo run -p x -- xir spec/xir-examples
cargo run -p x -- lower 某文件.x
cargo run -p x -- lower 某文件.x --xir 0.1
cargo run -p x -- tools spec/examples/photo_tools
cargo run -p x -- build runtime/host/demo/counting.x --out build
cargo run -p xhost -- build/counting.Counter.xs build/counting.Bumper.xs --call 2.bump=5 --call 1.get
```

`x build` 先解析包的依赖（下载 git 依赖、写 `x.lock`；`--locked` 不改锁，`--offline` 不联网，`--update` 重新选版本；`--json` 时诊断和镜像每条一行 JSON），再检查、降级，把每根线编译成一个可织入的镜像 `.xs`。`x check`、`x lower`、`x cases` 不联网也不改锁：git 依赖只用 `x.lock` 里已经锁定、已经下载的版本。

`x lower`、`x build` 默认产出 `xir 0.2`：会等待的代码编译成可以停下、交出执行权的状态机（spec/xir.md 12.6、第 13 节），`x build` 生成 ABI v6 镜像。`--xir 0.1` 产出旧版 `xir 0.1`（等待都是阻塞的），生成 ABI v5 镜像，用来复验旧镜像。

`x new` 建一个新项目，`x run` 编译并运行，参数写成 `名字=值`（spec/run.md）。

`x tools` 把每根线的工具说明打印成 JSON：工具的说明、参数和结果的 JSON Schema（含参数的范围和长度限制）、是否先出草稿、效应（spec/agent.md）。`x build` 在有工具的线的镜像旁边另写一份 `单元名.tools.json`。
