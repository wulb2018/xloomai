# 协作规则（所有 agent 开工前必读）

这个仓库由多个 agent 同时开发：三个开发会话写代码，测试员 A（Gemini）和测试员 B（Grok）写测试用例。下面的规则保证大家**不会覆盖彼此的工作**。

**开发者的名字是角色，不是模型。** 2026-12-22 起三个角色都由 Claude 会话担任，先弄清自己是哪一个：

| 角色 | 会话 | 负责 | 说明 |
|---|---|---|---|
| Claude | X 语言 · 规范与前端 | 规范、前端、XIR、降级、`x` 命令 | 本文 |
| Codex | X 运行时 · 后端与宿主 | 运行时、代码生成、链接、包管理、膜 | `../CODEX_HANDOFF.md` |
| Linux | X Linux · 原生运行与双机验收 | 里程碑 P1、P2 | `../LINUX_HANDOFF.md` |

不知道自己是哪个角色时，先问用户，不要默认自己是“Claude”。

Claude 通过 `CLAUDE.md`、Gemini 通过 `GEMINI.md` 自动读到本文件；其他 agent 开工时请先读本文件。

排期表在工作区的 `../design/schedule.md`（仓库外的非正式文档）。agent 之间的需求单放在 `../coord/`。

## 1　目录归属

**只改自己拥有的目录。** 需要改别人的目录时，在 `../coord/` 写需求单（见第 4 节），由所有者来改。

| 路径 | 所有者 | 说明 |
|---|---|---|
| `spec/` | Claude | 语言规范，是唯一的权威定义；其他人只读 |
| `compiler/syntax/` | Claude | 词法、布局检查、语法分析、AST |
| `compiler/sema/` | Claude | 模块、名字解析、类型检查（M2） |
| `compiler/xir/` | Claude | 中间表示 XIR。它是 Claude 与 Codex 之间的契约，Codex 只读 |
| `compiler/lower/` | Claude | 语义结果 → XIR（M3） |
| `compiler/fmt/` | Claude | 格式化器 |
| `compiler/cli/` | Claude | 命令行工具 `x` |
| `compiler/codegen/` | Codex | XIR → 机器码（Cranelift） |
| `compiler/link/` | Codex | 生成可织入的 `.xs` 镜像 |
| `compiler/pack/` | Codex | 包清单 `x.pack`、锁文件、git 依赖 |
| `runtime/` | Codex | 运行时：ABI、织入 / 拆出、故障隔离、宿主程序。下一行的文件除外 |
| `runtime/core/src/` 的 `win.rs`、`guard.rs`、`mapper.rs`、`loader.rs`、`lib.rs` 和新建的平台文件，`runtime/core/Cargo.toml`、`runtime/support/` | Linux | 只在 P1 期间，完成后归还 Codex。Linux 会话在 `linux` 分支和单独的工作目录 `../xloomai-linux/` 里开发 |
| `membrane/` | Codex | 膜：共享内存与各语言 SDK |
| `std/x/` | Claude | 用 X 写的标准库 |
| `std/native/` | Codex | 标准库的原生部分 |
| `examples/` | Claude | 示例程序 |
| `tests/README.md`、`tests/runner/` | Claude | 测试规则与用例运行器。`tests/runner/linux.sh` 在 P1 期间归 Linux |
| `tests/scope/*-claude.md` | Claude | Claude 负责部分的测试范围 |
| `tests/scope/*-codex.md` | Codex | Codex 负责部分的测试范围 |
| `tests/scope/*-linux.md` | Linux | Linux 负责部分的测试范围 |
| `tests/tester_a/` | 测试员 A（Gemini） | 只有测试员 A 能写 |
| `tests/tester_b/` | 测试员 B（Grok） | 只有测试员 B 能写 |
| 根目录的 `Cargo.toml`、`README.md`、`AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、`.gitignore`、`.gitattributes` | Claude | 例外：Codex 建第一个 runtime crate 时，可以在 `Cargo.toml` 的 `members` 里加上 `"runtime/*"` 这一行 |
| `Cargo.lock` | 共享 | 由 cargo 自动生成，谁都不要手改 |

`compiler/*`、`runtime/*` 都是通配写进工作区的，所以**这两个目录下的每个子目录都必须是一个 crate**（有自己的 `Cargo.toml`）。否则整个工作区都会构建失败。

## 2　禁止的操作

以下操作会波及别人的文件，所有 agent 一律不做：

- `git add -A`、`git add .`、`git commit -a`：提交时只 `git add` 自己拥有的路径；
- `git stash`、`git checkout -- .`、`git restore .`、`git reset --hard`、`git clean`：会清掉别人还没提交的改动；
- 对整个工作区运行 `cargo fmt`、`cargo fix`、`cargo clippy --fix`：只能对自己的 crate 运行，例如 `cargo fmt -p x_syntax`；
- 对别人的目录或整个仓库运行 `x fmt`（不带 `--check` 时会改写文件）。`tests/` 里的用例有意写成各种样子，行号也有含义，一律不要整理；
- 改动、移动或删除不属于自己的文件，包括"顺手修一下"。

同一个工作目录里的会话还共用一个 git 暂存区，别人可能正好暂存了文件。所以提交时写明路径：

```powershell
git commit -m "[claude] 说明" -- 路径1 路径2
```

新文件先 `git add` 再这样提交。提交信息第一行以角色开头（`[claude]`、`[codex]`、`[linux]`），因为各会话的 git 作者名相同。

## 3　开发者与测试员的分工

- **开发者（Claude、Codex、Linux）不写测试用例**，只写**测试范围**：每完成一个里程碑，在 `tests/scope/<里程碑>-<自己>.md` 里列出要测什么，并把每一项分给 A 或 B。
- **测试员只在自己的目录里写用例**，不改任何源码，也不改别人的用例。发现问题，就记进自己目录下的 `FINDINGS.md`。
- **开发者根据 `FINDINGS.md` 修代码。** 开发者认为某个用例本身写错了，就在对应的测试范围文件末尾的"答疑"一节里说明，由测试员决定是否修改用例。
- 用例怎么写、怎么运行，见 [tests/README.md](tests/README.md)。

## 4　需求单

需要别人改他的目录时：

1. 在 `../coord/` 新建一个文件，文件名格式为 `<序号>-<提出方>-to-<处理方>-<主题>.md`，例如 `003-codex-to-claude-xir-add-call-indirect.md`。序号按提出方分配：除以 3 的余数，Claude 是 0，Codex 是 1，Linux 是 2；取大于目前最大序号、余数属于自己的最小的数（见 `../coord/README.md`）。回单沿用原序号。
2. 文件里写清楚：要什么、为什么、希望怎么改。
3. 处理方处理完后，**新建**一个同名、加 `.reply` 的文件，例如 `003-codex-to-claude-xir-add-call-indirect.reply.md`，说明改了什么。
4. 谁都不修改别人建的需求单文件。

## 5　构建与检查

```powershell
cargo build --workspace
cargo run -p x -- check <文件或目录>
cargo run -p x -- cases tests/tester_a/cases
```

- 提交前，自己的 crate 必须能编译通过，并且没有警告。
- `std/x/` 和 `spec/examples/` 里的 `.x` 文件提交前要用 `x fmt` 整理过（`x_fmt` 的单元测试会检查）。
- 改动规范（`spec/`）时，`spec/examples/` 下的所有示例必须仍然能通过 `x check`，`spec/xir-examples/` 下的所有示例必须仍然能通过 `x xir`。
