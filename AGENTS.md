# 协作规则（所有 agent 开工前必读）

这个仓库由七个会话一起开发：三个规划会话定方向、写需求单、审查，三个编码会话照单写代码，一个测试员写用例、测试、合入。下面的规则保证大家**不会覆盖彼此的工作，也不会影响彼此的测试**。

**先弄清自己的代号。** 不知道自己是哪一个，先问用户。

| 代号 | 做什么 | 工作目录（分支） |
|---|---|---|
| `lang-plan`、`rt-plan`、`linux-plan` | 三个区域的规划：语言、运行时、Linux | 只读，不在本仓库改文件 |
| `lang-code` | 写语言区域的代码 | `xloomai-claude/`（`claude`） |
| `rt-code` | 写运行时区域的代码 | `xloomai-codex/`（`codex`） |
| `linux-code` | 写 Linux 区域的代码 | `xloomai-linux/`（`linux`） |
| `test` | 写用例、跑全量测试、合入 | `xloomai.com/`（`test`） |

- **开工以前读 `../team/README.md` 和自己那一页**（`../team/roles/` 下的 `plan.md`、`code.md`、`test.md`）。任务、交付、审查、商量分歧都在 `../team/` 里。以前的 `../coord/` 只留作记录。本文和 `../team/README.md` 不一样时，以那边为准。
- **分支名是历史名字。** `claude`、`codex` 两条分支放的是语言和运行时的代码，和由哪个模型来写没有关系。旧文档、旧提交里的“Claude”“Codex”“Linux”指语言、运行时、Linux 三个区域。
- Claude 通过 `CLAUDE.md`、Gemini 通过 `GEMINI.md`、Codex 直接读到本文件。其他 agent 开工时请先读本文件。

## 0　工作目录与合并

**每个会话只在自己的目录、自己的分支里工作。** 这些目录是同一个仓库的几个 worktree，都在工作区根目录下。各目录的未提交改动、暂存区、编译产物互相看不见，所以别人改到一半的代码不会影响你的编译和测试。

`xloomai-master/`（`master`）只用来合并，**谁都不在里面改文件、编译或测试**。仓库本体（`.git`）放在 `xloomai.com/` 里，其他目录都依赖它，所以这个目录不能删除、改名或移动。

| 分支 | 是什么 | 谁能推 |
|---|---|---|
| `claude`、`codex`、`linux` | 三个区域正在写的代码 | 各自的编码会话 |
| `test` | 合在一起、Windows 全量测试通过的版本，**大家开工都从这里更新** | 测试员 |
| `master` | 正式版。`test` 上的提交在 Linux 上也跑过，才快进到这里 | 测试员 |

### 0.1　开工和完工

主动执行，无需用户提醒。用户明确要求暂停、暂缓提交或暂缓推送时，以用户要求为准。

- **开工。** 先按外层规则同步协作仓库，再用 `git status -sb` 核对目录和分支。有不认识的未提交改动，不要动，告诉用户。编码会话每件任务以前运行：

  ```powershell
  git fetch origin
  git pull --ff-only --no-rebase
  git merge origin/test
  ```

  冲突在自己区域的文件里就解决，`git add 文件` 以后运行不写路径的 `git commit`。冲突在别人的文件里，停下来提问。

- **完工。** 每完成一步就提交，每完成一件就推送自己的分支。只提交自己改的明确路径（见第 2 节）。没有改动不造空提交。不得提交真实凭据、本机配置或私有协作材料。
- **核对。** 用 `git ls-remote origin refs/heads/分支名` 核对远端已收到提交。
- **合入。** 只有测试员把交付的提交合进 `test`、快进 `master`，做法见 `../team/roles/test.md`。编码会话不合、不推这两条分支。
- **异常。** 拉取无法快进或推送被拒时，先 `git fetch origin` 核对两端，能安全同步再重试。禁止强推。仍无法同步时保留现场，说明受阻的分支、尚未推送的提交和需要的配合，继续不受影响的工作。

### 0.2　共用的东西

- **外层仓库**（`team/`、`design/` 等）只有一份，大家共用工作目录和暂存区。一律用 `python team/team.py push "[代号] 说明" 文件` 提交。
- **`git stash`** 的内容在各目录之间是共用的，所以禁止使用。
- **电脑本身**：全量测试只有测试员跑，编码会话只编译、只测自己改到的 crate，并设 `CARGO_BUILD_JOBS=4`。和时间有关的用例偶尔失败时，单独重跑一次再下结论。

新建的目录里没有运行时测试要用的参考镜像，缺了会有 34 个 `r1_*`、`r2_*` 用例失败。从别的目录复制 `target/r1-regression/target/debug/*.xs` 和 `target/r1-regression/target/release/*.xs` 过来就行，或者用 `runtime/rebuild-r1.ps1` 重新生成。

## 1　目录归属

**只改自己区域的目录，并且只改需求单“可以改”里写的文件。** 需要改别的，停下来提问。

| 路径 | 区域 | 说明 |
|---|---|---|
| `spec/` | 语言 | 语言规范，是唯一的权威定义；其他人只读 |
| `compiler/syntax/` | 语言 | 词法、布局检查、语法分析、AST |
| `compiler/sema/` | 语言 | 模块、名字解析、类型检查（M2） |
| `compiler/xir/` | 语言 | 中间表示 XIR。它是语言和运行时之间的契约，运行时区域只读 |
| `compiler/lower/` | 语言 | 语义结果 → XIR（M3） |
| `compiler/fmt/` | 语言 | 格式化器 |
| `compiler/cli/` | 语言 | 命令行工具 `x` |
| `compiler/lsp/` | 语言 | 语言服务器 `x lsp`（I1） |
| `compiler/codegen/` | 运行时 | XIR → 机器码（Cranelift） |
| `compiler/link/` | 运行时 | 生成可织入的 `.xs` 镜像 |
| `compiler/pack/` | 运行时 | 包清单 `x.pack`、锁文件、git 依赖 |
| `runtime/` | 运行时 | 运行时：ABI、织入 / 拆出、故障隔离、宿主程序，包括 Linux 的平台代码。下面一行除外 |
| `runtime/mcp/`、`runtime/code/` | Linux | 智能体用的两个库：连 MCP 服务、按含义找代码（I2，需求单 063） |
| `membrane/` | 运行时 | 膜：共享内存与各语言 SDK |
| `std/x/` | 语言 | 用 X 写的标准库 |
| `std/native/` | 运行时 | 标准库的原生部分 |
| `examples/` | 语言 | 示例程序 |
| `editors/vscode/` | 语言 | VS Code 插件和语法高亮文件（I1） |
| `skills/x-lang/` | 语言 | 给大模型看的 X 语法手册，IDE 和别的编码 agent 都用这一份（I2） |
| `ide/` | 语言 | IDE 和它做出的软件里的智能体（I2）。单独的 cargo 工作区，根目录的全量测试不包括它；改了它，或者改了 `x build --json`、`xhost --control`，要在 `ide/` 里另外运行 `cargo test` |
| `docs/manual/` | 语言 | 给人看的 X 语言手册，`en/` 是英文版 |
| `.github/workflows/` 下除 `manual.yml` 以外的文件 | Linux | 在 GitHub 的机器上自动测试（F60） |
| `site/`、`.github/workflows/manual.yml` | 语言 | 手册网站，由 `docs/manual/` 生成，见 [site/README.md](site/README.md) |
| `editors/intellij/` | Linux | IntelliJ 系列的插件（I1，P2 之后做，需求单 039）；高亮文件用 `editors/vscode/` 里的那份 |
| `tools/` | Linux | 做安装包、造坏代码、测速度用的脚本和程序（R3、V1、B1，需求单 078） |
| `tests/README.md`、`tests/runner/` | 语言 | 测试规则与用例运行器 |
| `tests/scope/` | 各区域 | 测试范围。新写的用任务号作文件名，例如 `r15-lang-02.md`，谁的任务谁写 |
| `tests/tester_a/`、`tests/tester_b/` | 测试员 | 只有测试员能写。`tester_b/` 是历史名字，现在也归同一个测试员 |
| 根目录的 `Cargo.toml`、`README.md`、`AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、`.gitignore`、`.gitattributes` | 语言 | |
| `Cargo.lock` | 共享 | 由 cargo 自动生成，谁都不要手改 |

`compiler/*`、`runtime/*` 都是通配写进工作区的，所以**这两个目录下的每个子目录都必须是一个 crate**（有自己的 `Cargo.toml`）。否则整个工作区都会构建失败。

## 2　禁止的操作

以下操作会波及别人的文件，所有 agent 一律不做：

- `git add -A`、`git add .`、`git commit -a`：提交时只 `git add` 自己改的路径；
- `git stash`、`git checkout -- .`、`git restore .`、`git reset --hard`、`git clean`：会清掉还没提交的改动，`git stash` 还会动到别的目录存的内容；
- 切换分支（`git switch`、`git checkout 分支`），进别人的目录改文件，`git worktree remove`、`git worktree prune`、`git branch -D`，对已经合回 `master` 的提交做 `rebase` 或 `--amend`；
- 对整个工作区运行 `cargo fmt`、`cargo fix`、`cargo clippy --fix`：只能对自己的 crate 运行，例如 `cargo fmt -p x_syntax`；
- 对别人的目录或整个仓库运行 `x fmt`（不带 `--check` 时会改写文件）。`tests/` 里的用例有意写成各种样子，行号也有含义，一律不要整理；
- 改动、移动或删除不属于自己的文件，包括"顺手修一下"。

提交时写明路径，免得带上不该提交的文件：

```powershell
git commit -m "[lang-code] lang-02 说明" -- 路径1 路径2
```

新文件先 `git add` 再这样提交。提交信息第一行写 `[代号] 任务号 说明`，因为各会话的 git 作者名相同，检查的脚本也靠任务号认出改动。

## 3　编码会话与测试员的分工

- **编码会话不写测试员的用例**，只写自己 crate 的单元测试，和**测试范围** `tests/scope/<任务号>.md`：要测什么、应该看到什么。
- **测试员只在 `tests/tester_a/`、`tests/tester_b/` 里写用例**，不改任何源码。用例照需求单的验收和规范来写，不照代码写。
- 编码会话认为某个用例写错了，在 `work.md` 的“问题”里说明理由，由测试员决定是否修改。
- 用例怎么写、怎么运行，见 [tests/README.md](tests/README.md)。

## 4　需求单

要做什么，都在 `../team/` 的任务文件夹里：规划写 `order.md`，编码写 `work.md`，规划审查写 `review.md`，测试员写 `test.md`。**一个文件只有一个人写。** 有分歧开议题，见 `../team/README.md` 第 5 节。

## 5　构建与检查

```powershell
cargo build --workspace
cargo run -p x -- check <文件或目录>
cargo run -p x -- cases tests/tester_a/cases
```

- 提交前，改到的 crate 必须能编译通过，并且没有警告。
- `std/x/` 和 `spec/examples/` 里的 `.x` 文件提交前要用 `x fmt` 整理过（`x_fmt` 的单元测试会检查）。
- **改了语法、内置方法、标准库或诊断码，两份手册要一起改。** `docs/manual/` 的中文和 `docs/manual/en/` 的英文也要一起改。`cargo test -p x --test manuals` 检查手册里的每段代码、关键字表、标准库的名字，以及中英文的章节、代码块是否对得上；代码块怎么写见 `compiler/cli/tests/manuals.rs` 的开头。它不通过、又不归自己管时，提问。
- 改动规范（`spec/`）时，`spec/examples/` 下的所有示例必须仍然能通过 `x check`，`spec/xir-examples/` 下的所有示例必须仍然能通过 `x xir`。
