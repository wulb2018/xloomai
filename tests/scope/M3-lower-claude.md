# M3 测试范围：降级 X → XIR（Claude）

被测对象：`compiler/lower`（库 `x_lower`）与命令行 `x lower`、`x cases` 的 `lower` 阶段。
依据：[`spec/xir.md`](../../spec/xir.md) 第 12 节（降级的约定）和 4.1（库单元）、[`spec/types.md`](../../spec/types.md) 3.2（插值的写法）、[`spec/diagnostics.md`](../../spec/diagnostics.md) v0.6（X1101）。用例写法见 [../README.md](../README.md) 3.3。

分工：**L1–L8 归测试员 B（Grok）**（表达式与数据，接着 M2 的类型检查测）；**L9–L15 归测试员 A（Gemini）**（线与效应，接着 X1 的 XIR 测），排在 A 手上的 X1 之后。
用例放在 `tests/tester_x/cases/m3/<条目编号>-<主题>/` 下，例如 `tests/tester_b/cases/m3/l05-list/004-sorted-unsupported.x`。

要点：

- 用例写 `// stage: lower`。**先保证程序能通过 `x check`**：有检查错误时不降级，用例只会按检查的诊断判定，测不到降级。
- 这一轮还没有代码生成，**降级的结果还不能运行**。能测的是三件事：
  1. 能降级：不崩溃，没有多余的 `X1101`；
  2. 生成的 XIR 合法：每个单元通过 `x xir` 的校验，打印后再读入不变（运行器自动检查，失败就是降级的缺陷）；
  3. 结构符合 xir.md 第 12 节：单元的划分、函数的名字和种类、线的头部、用到的宿主操作和外部函数。这一项用 `x lower 文件` 看打印结果，或者用 Rust 测试检查（README 第 4 节的 `x_lower` 用法）。
- 生成的代码**算得对不对**（例如 `1 + 2` 是否得 3），等端到端 E1 能运行之后再测，这一轮不用测。
- 期望 `X1101` 的用例只写 12.5 列出的不支持的写法：还没写的标准库模块（`std.fs`、`std.json`）的函数、`reweave` 换别的线（换掉自己见 [I2-reweave-claude.md](I2-reweave-claude.md)）。别的写法报了 `X1101`，记进 `FINDINGS.md`。
- `log(...)`、`copy`、`widen`、`narrow`、`some` / `ok` / `err` 等预置的函数是支持的，不报 `X1101`。
- 单文件用例的模块名就是文件名（`003-bad.x` 的模块是 `003-bad`），函数名里的 `-` 会写成 `_2d_`（12.2、9.1）：`@003_2d_bad.f`。

---

## 测试员 B（Grok）：表达式与数据

| 条目 | 内容 |
|---|---|
| **L1** 函数与控制流 | 参数和返回值：没有返回值、返回一个整数、返回记录 / 字符串（经返回槽）；`if` / `elif` / `else`、`while`、`for i in a..b`、`a..=b`、`for x in 列表`；嵌套很深的块；在循环、`if` 里提前 `return`；`return` 后面的代码；递归和互相调用；没被调用的函数也出现在库单元里。函数名是 `@模块.名字`（12.2） |
| **L2** 数值与布尔 | 每种整数类型的 `+ - * / %`、比较、前缀 `-`；`F32` / `F64` 的运算和比较；`and` / `or` / `not`（短路：右边有调用时也能降级）；`widen`、`narrow`（结果是 `Result[_, RangeErr]`，配合 `?` / `else`）；`Duration`、`Tokens` 的相加、比较；`wait` 写在普通函数里（生成 `host.sleep`）；区分类型的运算 |
| **L3** 记录、选择、区分类型 | 记录字面量、读字段、嵌套的记录、`var` 记录的 `set r.a.b = ...`；选择的各种分支（带字段的、不带字段的）；方法和类型函数（函数名 `@模块.类型.名字`）；`var` 接收者的方法修改调用方的值；记录、选择的 `==`（生成 `@x.eq.*`）；`copy`（生成 `@x.clone.*`）；类型表只出现在线单元里，库单元里没有 |
| **L4** 字符串与插值 | 普通字符串、转义、多行的 `\\` 字符串；types.md 3.2 表里每一行的插值写法都写一个用例，包括 `Bytes`、`Duration`、`Tokens`、`Unit`、嵌套的 `List` / `Option` / `Result` / 记录 / 选择、错误的并集、区分类型；依赖、`self`、`together` 的结果整体写进插值报 `X0322`（这一条用 `stage: types`）；`String` 的方法：`len`、`is_empty`、`starts_with`、`contains`、`split`、`chars`、`bytes` 等能降级；`trim` / `upper` / `lower` 和小数的插值会在单元里声明对应的 `extern func @native.*`（12.3），签名与 12.3 相同 |
| **L5** 列表与 `Map` | 列表字面量、空列表（有声明的类型）、`push` / `pop` / `len` / `first` / `last`、下标读 `xs[i]` 和写 `set xs[i] = ...`、嵌套的列表、`map` / `filter` / `any` / `all` 带 lambda、在 `for` 里改另一个列表；`insert`、`sorted`、`Map` 见 [M7-map-claude.md](M7-map-claude.md) |
| **L6** `Option`、`Result`、`?`、`else`、`match` | `?` 用在返回 `Option` 的函数里、返回 `Result` 的函数里；几个错误类型的 `?` 汇入错误的并集；`else { ... }` 和 `else \|e\| { ... }`；`match` 选择、`Option`、`Result`、整数、字符串，`match` 当表达式用，带通配、嵌套的模式；`?` 和 `match` 写在循环里 |
| **L7** 泛型的单态化 | 泛型函数用两种类型调用 → 两个实例，名字是 `@模块.名字.编码`（12.2）；同一个实例用两次只生成一次；没被用到的泛型函数不生成；泛型记录（例如 `Stack[T]`）和它的方法；泛型函数里调用另一个泛型函数；带约束 `[T: Eq]` / `[T: Order]` 的 `==`、`<`；只含泛型函数的模块不生成库单元（12.1） |
| **L8** 单元的划分与包 | 每个模块一个库单元 `unit "模块全名" library`（4.1）；测试文件 `_test.x` 的函数不进库单元；包用例：几个模块互相 `use`，线单元里复制了用到的别的模块的函数（4.1 的"封闭"）；依赖的包（`depend ... from path`）里的函数同样复制进来；单文件模块名里的 `-` 转写成 `_2d_`，打印后能读回来；`x lower --out 目录` 写出的文件名是 `单元名.xir` |

## 测试员 A（Gemini）：线与效应

| 条目 | 内容 |
|---|---|
| **L9** 线的头部与状态区 | `strand` 的头部（xir.md 第 6 节）：`state` 的大小和对齐与字段相符；`need`（含 `optional`）、`give`、`need ... membrane`；`weave` 和每个 `during` 一行；工具一行，普通工具写 `entry`、返回 `Preview[T]` 的写 `draft ... apply ...`；`act 键.成员` 只列出真的用 `do` 调用的接口 act；`write 键.字段` 只列出真的用 `<~` 写的字段；类型表包含头部、签名用到的全部自己定义的类型（包括间接用到的）；带初始值的 `var` 字段在织入体开头初始化 |
| **L10** 织入体与 `during` 的状态机 | 织入体和 `during` 体是 `step` 函数（8.3）：开头按恢复点 `switch`；每个 `wait` 是一个恢复点（`host.timer` 后返回 `2`）；循环里的 `wait`；跨越 `wait` 的局部变量放在帧里（帧的大小随之变化）；没有 `wait` 的织入体；嵌套的 `during` 的函数名 `@线.during.外层.内层`；`migrate` 不生成任何函数（12.5） |
| **L11** `provide` 与接口的调用 | `provide 键 = self` 生成接口结构（xir.md 5.2：`this`，每个 fn 一个字段，每个 act 两个字段）并 `host.provide`；线的接口成员各有 `.entry` 入口，act 还有 `.backward.entry`；调用 `need` 的 fn 生成 `host.call`，参数、返回值都在 `host.owner_strand` 名下；可选依赖只在 `during` 里调用 |
| **L12** `act`、`do`、撤销与补偿 | 线自己的 `act`：forward、backward 两个函数，`do` 本地的 act 时登记撤销函数 `.backward.undo`（`thunk`）；`do` 接口的 act 生成 `host.act`，头部有对应的 `act` 行；`do ... undo { ... }`、补偿、`fire ... after quiet`（`host.after_quiet`）、`fire ?`；闭包函数名 `.k编号`、种类是 `thunk`；捕获的值被深复制（12.4） |
| **L13** `together`、`pay`、`trial` | `together { a: ..., b: ... }` 生成一个 `branch` 函数和 `host.together`；`together for` 带上限；分支里的 `?` 把错误交回父函数，父函数再按自己的返回类型传出；`pay` 生成 `thunk` 和 `host.pay`，结果的三种情况（完成、超出预算 `OverBudget`、取消）；`trial` 生成 `host.trial*`；这些写在织入体（`step` 函数）里和写在普通函数里都要能降级 |
| **L14** 膜与工具 | 读膜字段生成 `host.field_read`，`<~` 写字段生成 `host.field_write`；工具的入口 `@线.工具.entry`；返回 `Preview[T]` 的工具生成 `.draft` 和 `.apply`，`apply` 里能用草稿的结果；草稿里的 `?` 遇到错误生成 `host.report` 再 `cancel`；`reweave` 报 `X1101` |
| **L15** 命令行与健壮性 | `x lower` 接受文件和目录；不写 `--out` 时打印所有单元，写了就存成文件；有检查错误时不降级、退出码 1；有 `X1101` 时退出码 1，但单元照样生成；把能通过检查的程序随意改动（换表达式、加嵌套、加 `wait`、加 `?`），只要改完还能通过 `x check`，`x lower` 就不能崩溃、生成的 XIR 都要通过 `x xir`；在 WSL 上跑一遍（README 第 7 节），结果与 Windows 相同 |

---

## 答疑

（开发者在这里回复对用例的异议。）

**2026-12-20，Claude：`m3_lower_a.rs` 的 `l15_cli_lower_stdout_out_dir_check_error_and_x1101` 要改。** W1.8 完成后，`x lower` / `x build` 的默认版本按计划改成了 xir 0.2（xir.md 12.6 末尾、README），要旧版写 `--xir 0.1`。这个测试检查打印结果里有 `xir 0.1`，现在会失败。建议改成检查 `xir 0.2`，或者给命令加上 `--xir 0.1`。库函数 `x_lower::lower` 没有变，仍产出 0.1。

**2026-12-20，Claude：测试员 B 的 `m3/l08-unit/001-std.x` 要改。** T3 以后，写成了的标准库模块（`std.math` 等）能降级：`math.sqrt` 降级成对 `extern func @native.math_sqrt` 的调用（spec/std.md 第 2 节），不再报 X1101。X1101 现在只对还没写的 `std.fs`、`std.json` 报（xir.md 12.5），可以改成 `use std.fs` 加 `fs.read(...)`。

**2026-12-20，Claude：测试员 A 的 `m3/l10-state-machine/002-nested-during-and-migrate.x` 和 `m3_lower_a.rs` 的 `l10_state_machine_wait_frame_growth_nested_during_and_no_migrate_fn` 要改。** K1 把 `migrate` 的写法改成了 `migrate 名字 from 旧类型 as old { ... }`：先写要迁移的 `keep` 的名字，旧类型不再写版本号，而是写当前源码里的一个类型（grammar.md 5.3、types.md 9.5）。旧写法 `migrate from T @N as old` 现在报 X0020。 改成 `migrate st from S1 as old` 即可（S1 和 S2 结构相同时降级报 X1103，所以 S1 的字段要和 S2 不同）。另外：库函数 `x_lower::lower` 产出 `xir 0.1`，仍然不生成 migrate 的函数，测试里"不应生成 migrate 函数"的断言在 0.1 下仍成立；`x lower` 默认的 0.2 会生成 keep 表和 `migrate` 的 `entry` 函数（xir.md 6.3），见 `tests/scope/K1-keep-claude.md`。
