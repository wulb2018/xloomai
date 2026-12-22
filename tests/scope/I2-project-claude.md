# I2 测试范围：改自己的项目，语言侧（Claude）

被测对象：标准库模块 `std.project`（`std/x/project.x`）；`x test --json`、`x build --json` 的输出（`compiler/cli`）。
依据：[`spec/project.md`](../../spec/project.md)；[`spec/testing.md`](../../spec/testing.md) 6.2；[`spec/diagnostics.md`](../../spec/diagnostics.md) 第 1 节。

都归测试员 A。**不测真的读写文件**：`Project` 由宿主实现（需求单 048，Codex），完成以前没有提供方，测试里用假线代替。真的读写、检查、编译归 Codex 的范围。

示例是 [`spec/examples/self_update`](../../spec/examples/self_update/main.x)，在它的目录里运行 `x test` 应当 3 个都通过。

| 条目 | 内容 |
|---|---|
| **PJ1** 接口 | `need app: project.Project@1`（必需和 `optional`）能检查、降级、编译；`write` 不写 `fire` 报 X0411，签名没写 `uses fire` 报 X0441；写在 lambda 里报 X0442；结果不处理报 X0353；单文件程序里也能 `need` |
| **PJ2** 假线 | 测试文件里 `give app: project.Project@1` 的线，六个成员都能被调用，参数和结果原样传到（`Option` 有值和没有值、空列表、多个元素、中文、换行）；少实现一个成员报 X0450 |
| **PJ3** 辅助函数 | `Change.create`、`Change.edit`、`Change.remove` 的 `text`、`base` 各是什么；`has_errors`：空列表、只有警告、有错误；`Problem.text()`：有提示、没有提示、警告，和 `x check` 显示的逐字相同；`Tested.is_ok()`：有错误、有没通过的、只有警告；`Built.image(name)`：有、没有 |
| **PJ4** 工具 | `Entry`、`Source`、`Problem`、`Tested`、`Built`、`ProjectErr` 能作工具的参数和结果，`x tools` 有对应的 Schema；能用 `json.encode` 编码 |
| **PJ5** `x build --json` | 没有错误时每根线一行 `image`、`path`、`tools`（没有工具的线是 `null`），标准输出没有别的内容；有错误时每条诊断一行，和 `x check --json` 相同，退出码 1；只有警告时诊断行后面照样有镜像行。不写 `--json` 时输出和以前相同 |
| **PJ6** `x test --json` | 检查有错误时诊断写到标准输出，每条一行，退出码 2；没通过、没运行、快照不同的行都有 `text`，内容和不写 `--json` 时显示的一样（不含重跑的命令）；`text` 里的引号、换行、中文正确转义；每一行都是合法的 JSON |

## 答疑

（开发者在这里回复对用例的异议。）
