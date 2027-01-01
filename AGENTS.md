# 协作规则（所有 agent 开工前必读）

这个仓库由多个 agent 同时开发：三个开发会话写代码，测试员 A 写测试用例。下面的规则保证大家**不会覆盖彼此的工作，也不会影响彼此的测试**。

原来有两个测试员，2026-12-22 起只有测试员 A。**凡是写着"测试员 B"的工作，现在都由测试员 A 做**，用例仍放在 `tests/tester_b/`。

**开发者的名字是角色，不是模型。** 2026-12-22 起三个角色都由 Claude 会话担任，先弄清自己是哪一个：

| 角色 | 会话 | 负责 | 说明 |
|---|---|---|---|
| Claude | X 语言 · 规范与前端 | 规范、前端、XIR、降级、`x` 命令 | 本文 |
| Codex | X 运行时 · 后端与宿主 | 运行时、代码生成、链接、包管理、膜 | `../CODEX_HANDOFF.md` |
| Linux | X Linux · 原生运行与双机验收 | 里程碑 P1（已完成）、P2 | `../LINUX_HANDOFF.md` |

不知道自己是哪个角色时，先问用户，不要默认自己是“Claude”。

Claude 通过 `CLAUDE.md`、Gemini 通过 `GEMINI.md` 自动读到本文件；其他 agent 开工时请先读本文件。

排期表在工作区的 `../design/schedule.md`（仓库外的非正式文档）。agent 之间的需求单放在 `../coord/`。

## 0　工作目录与合并

**每个会话只在自己的目录、自己的分支里工作。** 这些目录是同一个仓库的几个 worktree，都在工作区根目录 `E:\AI_Projects\claude\Xlang` 下。各目录的未提交改动、暂存区、编译产物互相看不见，所以别人改到一半的代码不会影响你的编译和测试。

| 目录 | 分支 | 谁用 |
|---|---|---|
| `xloomai.com/` | `test` | 测试员 A |
| `xloomai-claude/` | `claude` | Claude |
| `xloomai-codex/` | `codex` | Codex |
| `xloomai-linux/` | `linux` | Linux |
| `xloomai-master/` | `master` | 只用来合并。**谁都不在里面改文件、编译或测试** |

仓库本体（`.git`）放在 `xloomai.com/` 里，其他目录都依赖它，所以这个目录不能删除、改名或移动。

### 每次开工自动拉取，完工自动提交并推送

所有开发会话和测试员 A 都主动执行，无需用户提醒。新任务和换电脑续做都适用。用户明确要求暂停、暂缓提交或暂缓推送时，以用户要求为准。

- **开工。** 用 `git status -sb` 和 `git remote -v` 核对目录、分支、同名上游和远端。使用配套工作区时先按外层规则同步协作仓库。随后在自己的目录依次运行以下命令，重读更新后的协作规则再开始修改或测试。

  ```powershell
  git -C ../xloomai-master pull --ff-only --no-rebase
  git pull --ff-only --no-rebase
  git merge master
  ```

- **完工。** 每完成一项就按第 0.1 或 0.2 节验证、提交并推送，只提交自己负责的明确路径（见第 2 节）。只推本次更新的分支。没有改动不造空提交。不得提交真实凭据、本机配置或私有协作材料。
- **核对。** 用 `git ls-remote origin refs/heads/分支名` 核对远端已收到提交，再汇报分支和短提交号。工作分支推送成功后，仍须单独确认已合回的 `master` 也已推送。
- **异常。** 有未提交改动先核对归属，不覆盖、不夹带。拉取无法快进或推送被拒时，先 `git fetch origin` 核对两端，能安全同步再重试。禁止强推。遇到分叉、冲突、网络或权限问题仍无法同步时，保留现场，立即说明受阻分支、尚未推送的提交和需要的配合，继续不受影响的工作。

### 0.1　开发者怎么合并

每完成一段工作，在自己的目录里执行以下步骤。命令中的 `claude` 换成自己的分支。

1. 提交自己的改动。
2. 先运行 `git -C ../xloomai-master pull --ff-only --no-rebase`，再运行 `git merge master`。开工和完工时的合并都只解决自己拥有的文件，解决后 `git add 文件`，再运行不写路径的 `git commit`。冲突在别人的文件里，停下来告诉用户。
3. 在自己的目录里跑全量测试：先 `cargo build --workspace`，再 `cargo test --workspace`（后一条不一定重新编译 `xhost.exe`，用例会用到旧的），以及 `wsl.exe bash tests/runner/linux.sh`。只改了文档时不用跑。
4. 和 `master` 相比**没有新增的失败**，依次推送工作分支、快进合回、推送正式版。每一步成功后再执行下一步。

   ```powershell
   git push origin claude
   git -C ../xloomai-master merge --ff-only claude
   git -C ../xloomai-master push origin master
   ```

   本地快进合回时若别人已先合，回到第 2 步重做。不要去掉 `--ff-only`，不要在 `xloomai-master/` 里解决冲突。未通过验收的工作不得合入 `master`。

发依赖本次交付的需求单、通知别人“已完成”之前，先确认正式版已经推送，并写明提交号。

### 0.2　测试员怎么测

1. 每一轮开始前，在 `xloomai.com/` 里完成上面的开工同步，然后用 `git log -1 --format=%h master` 查出提交号，写进这一轮的 `FINDINGS.md`。
2. 整轮都测这个版本。开发者同时在做什么，都不影响你。要复查某个修复时，等它合进 `master`，再按开工步骤同步。
3. 用例写好以后提交到 `test` 分支：只 `git add` `tests/tester_a/`、`tests/tester_b/` 下的文件。
4. 按第 0.1 节第 2 步更新并合入 `master`，跑一遍测试。然后依次运行 `git push origin test`、`git -C ../xloomai-master merge --ff-only test` 和 `git -C ../xloomai-master push origin master`。每一步成功后再执行下一步。
5. 因为产品有缺陷而失败的用例也合回去，并在 `FINDINGS.md` 里写明是哪几个。开发者据此区分"已知的失败"和"新增的失败"。

### 0.3　几个目录仍然共用的东西

- **外层仓库**（`design/`、`coord/`、`PROGRESS.md` 等）只有一份，大家共用工作目录和暂存区。按明确路径提交（见第 2 节），改完马上在外层仓库运行 `git push origin master` 并核对结果。
- **`git stash`** 的内容在各目录之间是共用的，所以仍然禁止使用。
- **电脑本身**：几个会话同时跑全量测试会变慢。和时间有关的用例偶尔失败时，单独重跑一次再下结论。

新建的目录里没有运行时测试要用的参考镜像，缺了会有 34 个 `r1_*`、`r2_*` 用例失败。从别的目录复制 `target/r1-regression/target/debug/*.xs` 和 `target/r1-regression/target/release/*.xs` 过来就行，或者用 `runtime/rebuild-r1.ps1` 重新生成。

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
| `compiler/lsp/` | Claude | 语言服务器 `x lsp`（I1） |
| `compiler/codegen/` | Codex | XIR → 机器码（Cranelift） |
| `compiler/link/` | Codex | 生成可织入的 `.xs` 镜像 |
| `compiler/pack/` | Codex | 包清单 `x.pack`、锁文件、git 依赖 |
| `runtime/` | Codex | 运行时：ABI、织入 / 拆出、故障隔离、宿主程序，包括 Linux 的平台代码。下面一行除外 |
| `runtime/mcp/`、`runtime/code/` | Linux | 智能体用的两个库：连 MCP 服务、按含义找代码（I2，需求单 063） |
| `membrane/` | Codex | 膜：共享内存与各语言 SDK |
| `std/x/` | Claude | 用 X 写的标准库 |
| `std/native/` | Codex | 标准库的原生部分 |
| `examples/` | Claude | 示例程序 |
| `editors/vscode/` | Claude | VS Code 插件和语法高亮文件（I1） |
| `skills/x-lang/` | Claude | 给大模型看的 X 语法手册，IDE 和别的编码 agent 都用这一份（I2） |
| `ide/` | Claude | IDE 和它做出的软件里的智能体（I2）。单独的 cargo 工作区，根目录的全量测试不包括它；改了它，或者改了 `x build --json`、`xhost --control`，要在 `ide/` 里另外运行 `cargo test` |
| `docs/manual/` | Claude | 给人看的 X 语言手册，`en/` 是英文版 |
| `.github/workflows/` 下除 `manual.yml` 以外的文件 | Linux | 在 GitHub 的机器上自动测试（F60） |
| `site/`、`.github/workflows/manual.yml` | Claude | 手册网站，由 `docs/manual/` 生成，见 [site/README.md](site/README.md) |
| `editors/intellij/` | Linux | IntelliJ 系列的插件（I1，P2 之后做，需求单 039）；高亮文件用 `editors/vscode/` 里的那份 |
| `tools/` | Linux | 做安装包、造坏代码、测速度用的脚本和程序（R3、V1、B1，需求单 078） |
| `tests/README.md`、`tests/runner/` | Claude | 测试规则与用例运行器 |
| `tests/scope/*-claude.md` | Claude | Claude 负责部分的测试范围 |
| `tests/scope/*-codex.md` | Codex | Codex 负责部分的测试范围 |
| `tests/scope/*-linux.md` | Linux | Linux 负责部分的测试范围 |
| `tests/tester_a/`、`tests/tester_b/` | 测试员 A | 只有测试员能写。分给"测试员 B"的范围，用例放在 `tests/tester_b/` |
| 根目录的 `Cargo.toml`、`README.md`、`AGENTS.md`、`CLAUDE.md`、`GEMINI.md`、`.gitignore`、`.gitattributes` | Claude | 例外：Codex 建第一个 runtime crate 时，可以在 `Cargo.toml` 的 `members` 里加上 `"runtime/*"` 这一行 |
| `Cargo.lock` | 共享 | 由 cargo 自动生成，谁都不要手改 |

`compiler/*`、`runtime/*` 都是通配写进工作区的，所以**这两个目录下的每个子目录都必须是一个 crate**（有自己的 `Cargo.toml`）。否则整个工作区都会构建失败。

## 2　禁止的操作

以下操作会波及别人的文件，所有 agent 一律不做：

- `git add -A`、`git add .`、`git commit -a`：提交时只 `git add` 自己拥有的路径；
- `git stash`、`git checkout -- .`、`git restore .`、`git reset --hard`、`git clean`：会清掉还没提交的改动，`git stash` 还会动到别的目录存的内容；
- 切换分支（`git switch`、`git checkout 分支`），进别人的目录改文件，`git worktree remove`、`git worktree prune`、`git branch -D`，对已经合回 `master` 的提交做 `rebase` 或 `--amend`；
- 对整个工作区运行 `cargo fmt`、`cargo fix`、`cargo clippy --fix`：只能对自己的 crate 运行，例如 `cargo fmt -p x_syntax`；
- 对别人的目录或整个仓库运行 `x fmt`（不带 `--check` 时会改写文件）。`tests/` 里的用例有意写成各种样子，行号也有含义，一律不要整理；
- 改动、移动或删除不属于自己的文件，包括"顺手修一下"。

外层仓库是大家共用的，别人可能正好暂存了文件。所以提交时写明路径（在自己的目录里也这样做，免得带上不该提交的文件）：

```powershell
git commit -m "[claude] 说明" -- 路径1 路径2
```

新文件先 `git add` 再这样提交。提交信息第一行以角色开头（`[claude]`、`[codex]`、`[linux]`），因为各会话的 git 作者名相同。

## 3　开发者与测试员的分工

- **开发者（Claude、Codex、Linux）不写测试用例**，只写**测试范围**：每完成一个里程碑，在 `tests/scope/<里程碑>-<自己>.md` 里列出要测什么，并把每一项分给测试员（以前的范围分给 A 或 B，现在都由 A 做）。
- **测试员只在 `tests/tester_a/`、`tests/tester_b/` 里写用例**，不改任何源码。发现问题，就记进用例所在目录的 `FINDINGS.md`。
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
- **改了语法、内置方法、标准库或诊断码，两份手册要一起改。** `docs/manual/` 的中文和 `docs/manual/en/` 的英文也要一起改。`cargo test -p x --test manuals` 检查手册里的每段代码、关键字表、标准库的名字，以及中英文的章节、代码块是否对得上；代码块怎么写见 `compiler/cli/tests/manuals.rs` 的开头。它不通过、又不归自己管时，写需求单给 Claude。
- 改动规范（`spec/`）时，`spec/examples/` 下的所有示例必须仍然能通过 `x check`，`spec/xir-examples/` 下的所有示例必须仍然能通过 `x xir`。
