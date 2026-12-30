# X 语言源码学习安排表

这份学习安排表专为**项目创建者本人**整理，用来从零开始系统读懂整个 X 语言仓库的源码。

你不需要按字母顺序把每个文件从头读到尾——最好的方式是**顺着一条 `.x` 源码从“文本 → AST → 类型检查 → XIR → 机器码 `.xs` → 运行时热织入与撤销”的生命线**，边跑命令、边看输出、边读对应的 Rust 实现。

---

## 一、项目全景与体量摸底

先对整个仓库的大小和模块分工心里有数（只统计源码与规范，不含大量测试 `.x` 用例）：

```text
  .x 源码 + x.pack
        │
        ├──▶ [compiler/pack]      包管理：解析 x.pack、下载 git 依赖、生成 x.lock（~1.1k 行）
        ├──▶ [compiler/syntax]    前端：词法 → 布局检查 → 语法分析 → AST（~3.2k 行）
        ├──▶ [compiler/sema]      语义：模块加载、名字解析、类型/效应/等待/脏值检查（~7.6k 行）
        ├──▶ [compiler/lower]     降级：类型化程序 → XIR（含单态化、状态机变换）（~7.6k 行）
        ├──▶ [compiler/xir]       中间表示 XIR：数据结构、文本读写、校验器（前后端契约，~4.7k 行）
        ├──▶ [compiler/codegen]   后端：Cranelift 把 XIR 编译成 Win64 COFF .obj（~1.3k 行）
        ├──▶ [compiler/link]      链接：构造 ABI 描述符，调用 rust-lld 生成 .xs PE 镜像（~0.45k 行）
        │
        ▼
  可织入的原生镜像 .xs（+ .tools.json）
        │
        ├──▶ [runtime/abi]        ABI v4/v5/v6 协议与线描述符（~0.6k 行）
        ├──▶ [runtime/execution]  纯宿主执行机制：队列、效应账本、预算、分层字段、代际内存（~1.4k 行）
        ├──▶ [runtime/core]       核心运行时：PE 映射、故障隔离、热织入/换线/拆出、状态机驱动、HTTP（~8.9k 行）
        ├──▶ [runtime/agent]      AI 工具协议：Schema 校验、JSON↔XIR 内存编解码、草稿与许可（~0.9k 行）
        ├──▶ [membrane]           膜：跨进程共享内存 + C/Go/Python/Rust SDK（~0.9k 行）
        └──▶ [runtime/host]       宿主命令行 xhost（~0.4k 行） / [runtime/test] 测试宿主 xtest
```

- **总源码规模**：约 **40,500 行 Rust** + **3,700 行语言规范与示例** + **500 行标准库与多语言 SDK**。
- **架构清晰度很高**：每个阶段边界干净，尤其是 `compiler/xir` 把编译器前中端和后端/运行时清晰地切开；`tests/scope/*.md` 记录了每一个里程碑做过什么，是最好的“功能目录”。

---

## 二、推荐学习节奏（共 7 个阶段，约 25 天）

假设每天投入 **1～1.5 小时**（如果周末集中看，2～3 周可完整走完一遍）。每个阶段都采用 **“先跑通 → 再看规范/接口 → 最后读核心代码 → 做自检”** 的四步法。

> **阅读心法（很重要）**：
> 1. **第一遍不要陷入细节**：遇到 `check.rs`（3606 行）、`runtime.rs`（1696 行）、`expr.rs`（1480 行）这种大文件，先看文件顶部注释、结构体定义和公开函数签名，按一条具体语法（比如 `counter.x`）追踪调用栈，不要逐行通读。
> 2. **善用 `x` 和 `xhost` 当“显微镜”**：每学一个阶段，就用命令行把中间产物打印出来对照源码看。
> 3. **把 `tests/scope/` 当地图**：里面按里程碑（`M1`、`M2`、`X1`、`M3`、`C1`、`R1`、`R2`、`W1`、`M5`、`M6`、`K1`、`T2`、`T3`、`T4`、`N1`）列出了所有特性，随时知道某个文件是为了哪个能力存在的。

---

### 准备阶段（Day 0）：建立体感，亲手跑通整条链路

**目标**：不读任何 Rust 代码，先把 X 语言编译和运行起来，亲眼看到“热织入、换线、撤销”的效果。

1. **先读文档**：
   - `README.md`（全文，65 行）
   - `AGENTS.md`（了解各目录归属，知道哪些是前端、哪些是后端/运行时）
2. **在仓库根目录依次执行**：
   ```powershell
   # 1. 构建整个工作区
   cargo build --workspace

   # 2. 体验语法树和检查
   cargo run -p x -- check spec/examples
   cargo run -p x -- parse runtime/host/demo/counting.x

   # 3. 体验降级后的 XIR（对比 0.2 状态机版与 0.1 阻塞版）
   cargo run -p x -- lower runtime/host/demo/counting.x
   cargo run -p x -- lower runtime/host/demo/counting.x --xir 0.1

   # 4. 体验生成 AI 工具说明 JSON
   cargo run -p x -- tools spec/examples/photo_tools

   # 5. 编译成 .xs 镜像并在宿主中热织入、热替换、热拆出
   cargo run -p x -- build runtime/host/demo/counting.x --out target/learn/e1
   cargo run -p xhost -- target/learn/e1/counting.Bumper.xs target/learn/e1/counting.Counter.xs --tools --call 2.get --call 1.bump=7 --replace 2 target/learn/e1/counting.DoubleCounter.xs --call 2.get --call 1.bump=3 --remove 1 --call 2.get
   ```
3. **自检**：观察第 5 步的输出——为什么先织入 `Bumper` 再织入 `Counter` 能自动激活？为什么替换成 `DoubleCounter` 后计数变成 2000，拆出 `Bumper` 后又变回 6？

---

### 第一阶段（Day 1–3）：先懂 X 语言本身（规范 + 示例 + 标准库）

**目标**：如果还不完全清楚 X 的语法和核心语义，直接看编译器会一头雾水。先用 3 天把“目标语言长什么样”彻底摸熟。

| 天数 | 必读文件 | 重点关注 |
|---|---|---|
| **Day 1** | `spec/examples/basics.x`<br>`spec/examples/counter.x`<br>`runtime/host/demo/counting.x`<br>`spec/grammar.md`（422 行） | X 的缩进/布局规则、`strand`、`interface`、`give`/`need`、`weave`、`act`（`forward`/`backward`）、`keep`/`migrate` 语法 |
| **Day 2** | `spec/modules.md`（99 行）<br>`spec/types.md`（303 行）<br>`spec/concurrency.md`（67 行）<br>`spec/examples/fanout.x`、`errors.x` | 包与模块、`during` 条件块、可撤销效应系统、`trial`、`together` 并行与取消、预算 `pay ... within` |
| **Day 3** | `spec/agent.md`（94 行）<br>`spec/net.md`（95 行）<br>`spec/std.md`（90 行）<br>`spec/testing.md`（138 行）<br>`spec/examples/photo_tools/`、`perf_tuner.x`<br>`std/x/*.x` | `tool` / `offer` 草稿与许可、`from shared` 共享内存膜、网络声明、标准库接口、`_test.x` 单元测试语法 |

**阶段自检**：
- 能口头讲清楚 `var` 和 `keep` 的区别。
- 能解释 `fn`、`act`、`tool`、`offer` 四种成员各自用在什么场合。
- 能看懂 `spec/examples/photo_tools/relight/relight.x` 和 `spec/examples/perf_tuner.x` 每一行在做什么。

---

### 第二阶段（Day 4–6）：命令行入口与编译器前端（`cli` + `syntax`）

**目标**：掌握编译器怎么把字符串变成 AST，以及统一诊断系统是怎么设计的。这一块代码干净、没有复杂算法，最适合作为读 Rust 源码的第一站。

| 天数 | 必读文件（按顺序） | 行数 | 阅读重点 |
|---|---|---|---|
| **Day 4** | `compiler/cli/src/main.rs`<br>`compiler/cli/src/json.rs`<br>`compiler/syntax/src/lib.rs`<br>`compiler/syntax/src/diag.rs`<br>`spec/diagnostics.md`（浏览错误码分段） | ~770 | 摸清 `x check / parse / lower / build / tools / test` 分别调用了哪几个 crate；了解 `Diag` 的结构与渲染 |
| **Day 5** | `compiler/syntax/src/token.rs`<br>`compiler/syntax/src/lexer.rs`<br>`compiler/syntax/src/layout.rs` | ~830 | 词法切分规则、文档注释 `///` 如何作为 Token 保留下来给 `tools.json` 用；布局检查做了什么 |
| **Day 6** | `compiler/syntax/src/ast.rs`<br>`compiler/syntax/src/parser.rs`（选读顶层与 `strand`）<br>`compiler/syntax/src/expr.rs`（重点看运算符优先级） | ~2,250 | 先把 `ast.rs` 完整读一遍建立数据结构全景，再去 `parser.rs` 和 `expr.rs` 对照语法规则看递归下降/Pratt 解析 |

**动手实验**：
- 用 `cargo run -p x -- parse spec/examples/counter.x` 把 AST 打出来，和 `ast.rs` 的枚举字段一一对应。
- 查看 `compiler/cli/src/cases.rs`（427 行），顺便了解测试员的 `.x` 用例是怎么被 `x cases` 运行和断言的。

**阶段自检**：
- 为什么词法错误或布局错误发生后，`parse_source_as` 会直接返回 `file: None`？
- `///` 文档注释保存在 AST 的什么位置？

---

### 第三阶段（Day 7–10）：包管理与语义分析（`pack` + `sema`）

**目标**：理解多文件/多包如何组织成 `World`，名字解析和类型检查怎么跑，以及 X 语言独有的静态分析（可等待分析、跨等待脏值检测、网络权限检查）。

| 天数 | 必读文件（按顺序） | 行数 | 阅读重点 |
|---|---|---|---|
| **Day 7** | `compiler/pack/README.md`<br>`compiler/pack/src/manifest.rs`<br>`compiler/pack/src/lock.rs`<br>`compiler/pack/src/lib.rs`、`git.rs` | ~1,120 | `x.pack` 清单解析、`x.lock` 8 列格式、本地路径与 Git 依赖解析、循环依赖检测 |
| **Day 8** | `compiler/sema/src/lib.rs`<br>`compiler/sema/src/load.rs`<br>`compiler/sema/src/stdlib.rs`、`prelude.rs`、`builtin.rs`<br>`compiler/sema/src/resolve.rs`（先看结构与阶段） | ~2,300 | `World` 如何把单文件、包目录、依赖包和内置 `std` 加载在一起；`ModTable` 和 `use` 导入解析 |
| **Day 9** | `compiler/sema/src/ty.rs`<br>`compiler/sema/src/typed.rs`<br>`compiler/sema/src/check.rs`（**分主题跳读**） | ~4,070 | **先精读 `ty.rs` 和 `typed.rs`**（搞懂类型表示与“类型检查产出了什么表给降级器用”）；再在 `check.rs` 里按函数搜索 `strand` 检查、效应检查、泛型实例化、表达式推断 |
| **Day 10** | `compiler/sema/src/exhaust.rs`<br>`compiler/sema/src/netperm.rs`<br>`compiler/sema/src/waits.rs`<br>`compiler/sema/src/stale.rs` | ~1,180 | **X 语言最有特色的四个静态检查**：`match` 穷尽检查、网络主机权限、`waits` 标注哪些函数会等待（供后续编译成状态机）、`stale` 检查跨越等待点后读取旧值（X0460） |

**阶段自检**：
- `x check` 和 `x build` 在加载依赖时有什么区别？（提示：看 `sema/src/lib.rs` 的 `load_program` vs `load_program_resolved`）
- `waits.rs` 分析的结果，为什么要传给后面的 `lower`？
- 什么是 `stale.rs` 要拦截的“跨等待脏值”问题？

---

### 第四阶段（Day 11–14）：核心契约 XIR 与降级（`xir` + `lower`）

**目标**：**这是整个编译器最核心的承上启下部分**。看懂了 XIR 和降级，你就打通了高级语言语法到底层机器码之间的桥梁。

| 天数 | 必读文件（按顺序） | 行数 | 阅读重点 |
|---|---|---|---|
| **Day 11** | `spec/xir.md`（669 行，**务必精读**）<br>`spec/xir-examples/perf_tuner.xir`、`till.xir` | ~1,040 | 理解 XIR 的设计哲学：SSA 基本块、机器类型 vs 规范类型文本、宿主调用、`step` 状态机函数、ABI 布局约定 |
| **Day 12** | `compiler/xir/src/lib.rs`<br>`compiler/xir/src/ir.rs`<br>`compiler/xir/src/xtype.rs`<br>`compiler/xir/src/verify.rs`（浏览校验规则） | ~2,840 | `Unit` / `Strand` / `Func` / `Op` 数据结构；类型大小与对齐计算（`xtype.rs`）；校验器如何充当前后端契约守门员（`text.rs` / `print.rs` 是纯序列化，可略读） |
| **Day 13** | `compiler/lower/src/lib.rs`<br>`compiler/lower/src/cx.rs`<br>`compiler/lower/src/build.rs`<br>`compiler/lower/src/layout.rs`<br>`compiler/lower/src/strand.rs` | ~2,230 | 降级总流程：如何为每根线生成一个 `Unit`、如何做泛型单态化（按需入队 `Job`）、状态结构体布局、`weave`/`during`/`keep`/`migrate` 如何映射到线头 |
| **Day 14** | `compiler/lower/src/effects.rs`<br>`compiler/lower/src/step.rs`<br>`compiler/lower/src/tools.rs`<br>`compiler/lower/src/rt.xir`（浏览）<br>`compiler/lower/src/body.rs` & `expr.rs`（按需查） | ~2,240+ | **`step.rs` 是精华**：如何把包含等待点的控制流自动切分成状态机帧与恢复点！`effects.rs` 负责 `act`/`trial`/`together`/`hold`；`tools.rs` 负责把 AST 注释和类型变成 JSON Schema；`body.rs`/`expr.rs` 查一两个代表性语句即可 |

**动手实验**：
- 找一个带等待或 `during` 的示例（如 `runtime/core/examples/shop.x` 或 `spec/examples/fanout.x`），运行：
  ```powershell
  cargo run -p x -- lower runtime/core/examples/shop.x
  ```
  对照输出里的 `step` 函数和帧槽位读写，回看 `step.rs` 和 `spec/xir.md` 第 13 节。
- 运行 `cargo run -p x -- xir spec/xir-examples`，理解为什么手写的 `.xir` 可以绕过前端直接测试后端。

**阶段自检**：
- 为什么降级完一个单元后，在 `lower/src/lib.rs` 里还要执行 `fix_frames`？
- `xir 0.1` 和 `xir 0.2` 的本质区别是什么？

---

### 第五阶段（Day 15–17）：后端代码生成、链接与 ABI（`abi` + `codegen` + `link`）

**目标**：这部分总代码量只有 ~2,500 行，极其精炼。读完后你会彻底明白 X 语言是如何“没有虚拟机、直接变成可热插拔的 Windows x64 原生 `.xs` 镜像”的。

| 天数 | 必读文件（按顺序） | 行数 | 阅读重点 |
|---|---|---|---|
| **Day 15** | `compiler/codegen/README.md`<br>`runtime/abi/src/lib.rs`<br>`runtime/abi/src/v5.rs`<br>`runtime/abi/src/v6.rs`<br>`runtime/support/src/lib.rs` | ~760 | 理解 ABI 演进（v4 → v5 → v6）：唯一导出符号 `x_strand_v0`、`StrandDesc` 头部结构、操作号表（`v5.rs` / `v6.rs`）如何把镜像调用统一路由回宿主 |
| **Day 16** | `compiler/codegen/src/lib.rs`<br>`compiler/codegen/src/ops.rs`<br>`compiler/codegen/src/lower.rs`<br>`compiler/codegen/src/v5.rs` | ~1,300 | Cranelift 0.132 如何生成 Win64 机器码：调用约定（第一个参数固定是 `host` 上下文、多返回值通过结果区传出）、每条 XIR 指令怎么翻成 Cranelift IR、v5/v6 宿主适配器桩函数怎么生成 |
| **Day 17** | `compiler/link/src/lib.rs`<br>`compiler/link/src/descriptor.rs`<br>`compiler/link/src/image.rs`<br>`compiler/codegen/src/bin/xir-build.rs` | ~490 | `descriptor.rs` 如何把元信息、类型表、端口、工具、膜字段编码进只读段；`image.rs` 如何调用 `rust-lld` 链接并校验生成的 PE 文件（拒绝 `DllMain`、拒绝导入表、拒绝 RWX 节） |

**动手实验**：
```powershell
cargo run -p x_codegen --bin xir-build -- compiler/codegen/examples/hello.xir target/learn/hello.xs
cargo run -p x_runtime --bin xrt-inspect -- target/learn/hello.xs
cargo run -p xhost -- target/learn/hello.xs
```
对照 `xrt-inspect` 打印出的节区与描述符信息，回看 `descriptor.rs` 和 `abi/src/v6.rs`。

**阶段自检**：
- 为什么 `.xs` 镜像不需要依赖 C 运行库（CRT），也不用操作系统加载 DLL 导入表？
- 如果镜像里执行了 `host.call`，机器码层面到底调用了什么地址？

---

### 第六阶段（Day 18–22）：运行时与热织入引擎（`execution` + `core` + `host`）

**目标**：这是 X 语言**最核心的创新所在**（Cordis 论文中的时空可组合性、可撤销效应、故障隔离、换线状态迁移都在这里）。运行时总共约 10.7k 行，按 **“无 unsafe 的纯机制 → 装载与安全 → 生命周期状态机 → v5/v6 宿主执行”** 四层逐层攻破。

| 天数 | 必读文件（按顺序） | 行数 | 阅读重点 |
|---|---|---|---|
| **Day 18** | `runtime/README.md`（226 行，**精读**）<br>`runtime/execution/src/lib.rs`<br>`runtime/execution/src/queue.rs`<br>`runtime/execution/src/effects.rs`<br>`runtime/execution/src/budget.rs` | ~900 | `x_execution` 全程 `#![forbid(unsafe_code)]`，概念极其清晰：单线串行 FIFO 调用队列、可嵌套 `trial` / `together` 效应撤销账本、token 与单调时钟预算 |
| **Day 19** | `runtime/execution/src/field.rs`<br>`runtime/execution/src/generations.rs`<br>`runtime/execution/src/owner.rs`<br>`runtime/execution/src/scheduler.rs`<br>`runtime/execution/src/scheduler/clock.rs` | ~740 | 分层覆盖字段与 Drift 检测；无 GC 的“主人 + 代际读者”逐值回收模型；协程/状态机调度器与**虚拟时钟**（确定性时间推进） |
| **Day 20** | `runtime/core/src/lib.rs`<br>`runtime/core/src/mapper.rs`<br>`runtime/core/src/region.rs`<br>`runtime/core/src/guard.rs`<br>`runtime/core/src/iface.rs` | ~1,100 | **底层硬核部分**：自写 Windows PE 映射器（手写重定位 + `VirtualAlloc`/`VirtualProtect` 权限设置）、每线独立内存区、SEH 故障隔离（线内崩溃/栈溢出如何不带崩宿主）、接口前缀指纹匹配 |
| **Day 21** | `runtime/core/src/plan.rs`<br>`runtime/core/src/tools.rs`<br>`runtime/core/src/desk.rs`<br>`runtime/core/src/runtime.rs`（**抓主流程**）<br>`runtime/core/src/runtime/scopes.rs` | ~2,750 | 织入计划与 `during` 作用域树；工具表代际安全注销；草稿台 `Desk`；在 `runtime.rs` 里重点追踪 4 个入口：`weave`、`unweave`、`reweave`、`transaction`（含依赖解析与拓扑逆序撤销） |
| **Day 22** | `runtime/core/src/runtime/v5.rs`<br>`runtime/core/src/runtime/v5/steps.rs`<br>`runtime/core/src/runtime/v5/operations.rs`<br>`runtime/core/src/runtime/v5/keep.rs`<br>`runtime/core/src/runtime/v5/memory.rs`<br>`runtime/host/src/main.rs` | ~2,060 | ABI v5/v6 镜像如何接入宿主：状态机步进驱动 `steps.rs`、所有宿主操作分发 `operations.rs`、换线时的 `keep` 快照导出/导入与 `migrate`（`keep.rs`）；最后读 `xhost/src/main.rs` 串起整个宿主 API |

> 注：`runtime/core/src/runtime/v5/` 下还有 `metadata.rs`、`ports.rs`、`tools.rs`、`drafts.rs`、`net/*`、`testing.rs`，可在第七阶段按主题专题阅读。

**动手实验**：
```powershell
# 体验虚拟时间调度（60 分钟的提醒在瞬间跑完）
cargo run -p x -- build runtime/host/demo/clock.x --out target/learn/clock
cargo run -p xhost -- --virtual-time --wait-ms 1000 target/learn/clock/clock.Reminder.xs --call 1.now
```

**阶段自检**：
- 拆出一根“被其他线依赖的提供方”时，运行时按什么顺序撤销消费方和提供方？
- 线里的原生代码发生空指针解引用或 panic 时，`guard.rs` 怎么保证宿主进程不崩？
- 热替换（`reweave`）时如果新版本激活失败，旧版本和它的 `keep` 状态是怎么回滚恢复的？

---

### 第七阶段（Day 23–25）：AI Agent 工具、膜（Membrane）、网络、标准库与测试体系

**目标**：把 X 语言对外交互的四大触手（面向 AI 模型、面向外部进程、面向网络、面向开发者测试）全部收尾串通。

| 天数 | 必读文件（按顺序） | 行数 | 阅读重点 |
|---|---|---|---|
| **Day 23（AI 工具）** | `runtime/agent/src/lib.rs`<br>`runtime/agent/src/schema.rs`<br>`runtime/agent/src/codec.rs`<br>`runtime/core/src/runtime/v5/tools.rs`、`drafts.rs` | ~1,230 | 宿主如何把 `.tools.json` 和 `.xs` 镜像的二进制类型表做签名核对；JSON 参数如何直接编码成 XIR 内存布局传入原生代码；`offer` 草稿封存与一次性 `Permit` 签发提交 |
| **Day 24（膜 & 网络）** | `membrane/README.md`<br>`membrane/src/lib.rs`、`windows.rs`、`ffi.rs`<br>`membrane/python/xmembrane.py`、`go/segment.go`<br>`runtime/core/src/runtime/membrane.rs`<br>`runtime/core/src/runtime/v5/net/mod.rs`、`gateway.rs` | ~1,250 | Windows 共享内存段 + 元数据区 + 锁协议；外部进程（C/Go/Python）与 X 线共享内存时的比较并恢复（Drift 保护）；Tokio HTTP 网关如何桥接到 X 的激活队列与权限白名单 |
| **Day 25（标准库 & 测试体系）** | `std/native/src/lib.rs`<br>`std/x/*.x`<br>`compiler/lower/src/testunit.rs`<br>`compiler/cli/src/test.rs`<br>`runtime/test/src/main.rs`<br>`runtime/core/src/runtime/v5/testing.rs`<br>`tests/README.md` | ~1,800 | 原生标准库如何通过操作号暴露给 X；`x test` 如何把 `_test.x` 编译成测试单元镜像并在隔离的 `xtest` 子进程 + 虚拟时钟中运行并比对工具快照 |

**动手实验**：
```powershell
# 1. 体验 AI 工具的 JSON 调用与草稿审批流程
cargo run -p x -- build spec/examples/acme_canvas --out target/learn/art
cargo run -p x -- build spec/examples/photo_tools --out target/learn/art
cargo run -p xhost -- target/learn/art/acme_canvas.MemCanvas.xs target/learn/art/photo_tools.relight.Relight.xs --draft-ms 30000 --call-json '2.brighten={"by":16}' --discard 1

# 2. 体验 X 语言自带的单元测试 runner
cargo build -p x -p xtest
./target/debug/x.exe test spec/examples/geometry --json
```

---

## 三、按主题反查：从“我想看某个功能”直达源码

熟悉主干之后，以后你想单独钻研某一个特性，可以按这张速查表直接跳进去看：

| 你想了解的机制 | 直达文件路线（从上到下） |
|---|---|
| **热替换时 `keep` 状态如何交接 / `migrate`** | `spec/types.md` → `compiler/lower/src/strand.rs` → `compiler/link/src/descriptor.rs` → `runtime/core/src/runtime/v5/keep.rs` → `runtime/core/src/runtime.rs` |
| **异步等待如何编译成无栈状态机（W1）** | `spec/xir.md`（第 13 节）→ `compiler/sema/src/waits.rs` → `compiler/sema/src/stale.rs` → `compiler/lower/src/step.rs` → `runtime/core/src/runtime/v5/steps.rs` |
| **可撤销效应 `act` / `trial` / `together`** | `spec/concurrency.md` → `compiler/lower/src/effects.rs` → `runtime/execution/src/effects.rs` → `runtime/core/src/runtime/v5/operations.rs` |
| **AI 工具自动生成 Schema 与草稿审批（M5）** | `spec/agent.md` → `compiler/lower/src/tools.rs` → `runtime/agent/src/schema.rs` & `codec.rs` → `runtime/core/src/desk.rs` |
| **跨进程共享内存控制外部程序（M6）** | `membrane/README.md` → `membrane/src/windows.rs` → `runtime/core/src/runtime/membrane.rs` → `runtime/execution/src/field.rs` |
| **原生 `.xs` 镜像安全装载与崩溃隔离（R1）** | `compiler/link/src/image.rs` → `runtime/core/src/mapper.rs` → `runtime/core/src/guard.rs` → `runtime/core/src/region.rs` |
| **HTTP 客户端与服务端网关（N1）** | `spec/net.md` → `compiler/sema/src/netperm.rs` → `runtime/core/src/runtime/v5/net/mod.rs`、`gateway.rs`、`wire.rs` |
| **为什么有这么多里程碑编号（M1/M2/W1/K1...）** | 直接翻 `tests/scope/` 目录下的所有 `.md` 文件，每个文件 10～50 行，半小时就能看清整个项目的演化史 |

---

## 四、读完后的巩固建议（从“看懂”到“能改”）

单纯“看代码”很容易过一周就忘。建议在完成阶段 1～6 后，**新建一个自己的实验分支**，挑 2～3 个极小的动手练习来做一遍（做完随时丢弃分支即可）：

1. **前端小练习**：给 `x parse` 或 `x check` 加一条简单的统计打印（比如统计文件里有多少根 `strand` 和 `tool`），熟悉 `x_syntax::ast` 的遍历方式。
2. **中端 + 标准库小练习**：照着 `std/native/src/lib.rs` 和 `std/x/math.x` 的写法，追踪一个现有函数（比如 `std.math.sqrt`）从 `std/x/math.x` → `sema` → `lower` → `codegen` → `abi` → `runtime/core/src/runtime/v5/operations.rs` → `std/native` 的完整 7 层链路，画一张自己的笔记图。
3. **运行时小练习**：写一个自己的迷你 `.x` 程序（两根互相配合的线，带一个 `keep` 状态、一个 `act`、一个 `tool`），用 `x build` 编译并在 `xhost` 中反复 `weave` / `--call-json` / `--replace` / `--remove`，对照 `Event` 日志验证你对运行时状态机的理解。
