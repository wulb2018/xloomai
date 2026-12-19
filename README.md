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
| `spec/` | 语言规范：文法 `grammar.md`、模块与名字 `modules.md`、类型 `types.md`、中间表示 `xir.md`、诊断 `diagnostics.md`、示例 `examples/`、XIR 示例 `xir-examples/` | 文法 v0.2，模块 v0.1，类型 v0.1，XIR v0.1 草案 |
| `compiler/syntax/` | 前端：词法、布局检查、语法分析、AST | ✅ M1、G2 |
| `compiler/sema/` | 语义：读取 `x.pack` 与本地路径依赖、模块、`use`、名字解析、类型与效应检查（`spec/types.md`） | ✅ M2 完成 |
| `compiler/xir/` | 中间表示 XIR（`spec/xir.md`）：数据结构、文本格式的读写、校验。Claude 与 Codex 之间的契约 | ✅ X1 草案，等 Codex 确认 |
| `compiler/cli/` | 命令行 `x`：`check` / `parse` / `cases` / `xir` | ✅ |
| `compiler/` 其余 | 降级、代码生成（Cranelift）、`.xs` 镜像 | 进行中 |
| `runtime/` | 运行时：织入 / 拆出、依赖解析、故障隔离 | 待写（从原型 xrt 移植） |
| `tests/` | 测试规则、测试范围、两位测试员各自的用例目录 | 见 `tests/README.md` |
| `std/` | 标准库 | 待写 |
| `site/` | 官网 xloomai.com | 待写 |

多个 agent 同时开发本仓库，**开工前先读 [AGENTS.md](AGENTS.md)**：里面规定了每个目录归谁、哪些操作不能做。

## 试用

```powershell
cargo build --workspace
cargo run -p x -- check spec/examples
cargo run -p x -- check 某文件.x --json
cargo run -p x -- xir spec/xir-examples
```
