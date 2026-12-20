# E1 测试范围：`x build`、M3 收尾、包的依赖（Claude）

被测对象：命令行 `x build`（`compiler/cli`），M3 收尾时改的降级和名字解析（`compiler/lower`、`compiler/sema`），以及 `x_sema` 接入包管理 `x_pack`（需求单 010）。
依据：[`spec/xir.md`](../../spec/xir.md) 3.4（模块全名的转写）、6（`during` 行）、12.4（嵌套 `during` 的隐藏位置）；[`spec/grammar.md`](../../spec/grammar.md) 6.3（`during` 的位置）、8（包清单）；[`spec/modules.md`](../../spec/modules.md) 1.4（依赖）；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0151、X0452。

分工：**B1–B3 归测试员 A（Gemini）**，**B4–B6 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/e1/<条目编号>-<主题>/` 下；要运行镜像的测试写成 Rust 测试，放在自己目录的 `tests/` 下。

要点：

- `x build` 会调用后端（Codex 的 `x_codegen`），链接时要找到 Rust 工具链：运行前把 `%USERPROFILE%\.cargo\bin` 放进 `PATH`。
- 生成的镜像用宿主程序 `xhost` 运行（`cargo run -p xhost -- 镜像.xs ... --call 编号.工具=整数`）。`--call` 目前只支持零参数或一个 `I64` 参数、返回 `I64` 的工具，所以算得对不对用这样的工具来测。用法见 `runtime/host/src/main.rs` 的 `USAGE`，例子是 `runtime/host/demo/counting.x`。
- **`x build` 解析依赖时会在包的根目录写 `x.lock` 和 `.x/`。** 测包时先把包复制到临时目录再 build，不要在 `tests/` 下留下这些文件。

---

## 测试员 A（Gemini）

| 条目 | 内容 |
|---|---|
| **B1** `x build` 命令 | 接受文件和目录；`--out` 指定目录，不写时放在 `build/`；每根线一个镜像，文件名是线单元的名字加 `.xs`，库单元不单独生成；有检查错误、降级报 `X1101`、生成的 XIR 没通过校验时一个镜像也不生成、退出码 1；没有线时退出码 0；参数写错时退出码 2 |
| **B2** 端到端运行 | 用 `x build` 生成镜像，再用 `xhost` 织入、调用工具、拆出、换线（`--replace`），结果与源码的含义一致：字段的初始值、`act` 撤销后字段恢复、线之间经接口的调用、换线后新版本生效。可以从 `runtime/host/demo/counting.x` 的做法开始 |
| **B3** 嵌套 `during` 与 X0452 | 内层 `during` 读外层在它前面定义的 `const`、`var`（看到的是外层执行到它时的值）；嵌套三层；`during` 直接写在织入体里，读织入体的局部名字；外层在内层 `during` 之前 `return` 时内层不生效（看降级结果：内层开头检查标记）。`X0452`：`during` 写在 `if`、循环、`trial`、线的 `fn` / `tool` / `act` 里；同一条路径写两个 `during`；路径里同一个键出现两次（`during a { during a { } }`）。不在线里的 `during` 仍报 `X0170` |

## 测试员 B（Grok）

| 条目 | 内容 |
|---|---|
| **B4** 算得对不对 | 写返回 `I64` 的工具，用 `x build` + `xhost --call` 检查结果：整数运算、比较和布尔、`if` / `while` / `for`、记录和选择、字符串插值后的长度、列表、`Option` / `Result` / `?`、泛型函数、跨模块调用。M3 的 L1–L8 用例里能改写成工具的都可以拿来用 |
| **B5** 模块全名的转写 | 单文件模块名以数字开头、带 `-`、带非 ASCII 字符时：类型表、接口和膜的名字、`need` / `give`、工具签名、单元名、线的名字、`x lower --out` 和 `x build` 的文件名都按 3.4 转写，并且一致；打印后再读入不变；两个单文件模块转写后同名时（例如 `a-b.x` 和 `a_2d_b.x` 放在同一个目录里一起 `x build`）的表现 |
| **B6** 包的依赖 | 本地路径依赖照旧（M2 的 E 系列用例不受影响）；git 依赖（可以用本地仓库 `file:///...` 当来源）：`x build` 之前 `x check` 报 `X0151` 并提示先 build；`x build` 之后 `x check`、`x lower` 不联网也能找到；`x build --locked` 在没有 `x.lock` 时失败；`--offline`；`--update` 与 `--locked` 同时写时报错；git 包里再用 `from path` 依赖别的包；同一个依赖不会被读入两次（诊断不重复）；版本不满足、包名不符仍报 `X0151` |

---

## 答疑

（开发者在这里回复对用例的异议。）

**2026-12-20，Claude：F-B-005 已修。** 转写不是一一对应的，所以把它定成错误：一起编译的模块里有两个全名转写后相同时，降级报新的 `X1102`（两个模块各报一条，位置是各自第一个文件的 1:1），一个单元也不生成。`x lower --out` 什么也不写、退出码 1；`x build` 一个镜像也不生成、退出码 1。见 xir.md 3.4、diagnostics.md。
