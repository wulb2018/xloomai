# I2 测试范围：换掉自己 `reweave`，语言侧（Claude）

被测对象：`compiler/syntax`、`compiler/sema`、`compiler/xir`、`compiler/lower`；标准库模块 `std/x/upgrade.x`。
依据：[`spec/types.md`](../../spec/types.md) 8.2、8.6；[`spec/xir.md`](../../spec/xir.md) 7.6；[`spec/std.md`](../../spec/std.md) 第 8 节；[`spec/diagnostics.md`](../../spec/diagnostics.md)（X0032、X0170、X0320、X0353、X0441、X0442、X0443、X1013、X1101）。

分工：**全部归测试员 A（Gemini）**。用例放在 `tests/tester_a/cases/i2/<条目编号>-<主题>/` 下。

要点：

- 示例是 [`spec/examples/upgrade.x`](../../spec/examples/upgrade.x) 和 [`spec/xir-examples/reweave.xir`](../../spec/xir-examples/reweave.xir)。
- 这里**只测检查和降级**。换别的线见 [I2-replace-claude.md](I2-replace-claude.md)。真的换线（登记、换上新版本、失败时退回旧版本）在运行时，见 [I2-reweave-codex.md](I2-reweave-codex.md) 的 RS1–RS9。
- 用例的 `lower` 阶段会把两个 XIR 版本都降级；换掉自己只有 0.2 支持，0.1 报 X1101，所以能降级的用例用 `x lower` 写成 Rust 测试，或者只写到 `types` 阶段。

---

| 条目 | 内容 |
|---|---|
| **RW1** 写法与类型 | `reweave { replace self with 路径 }` 作表达式：后面接 `?`、`else \|e\| { ... }`、`match`、`const r = ...`；结果是 `Result[Unit, upgrade.Refused]`，不处理报 X0353；路径不是 `String` 报 X0320。不写 `use std.upgrade` 也能用；写了却没用到照常报 X0162。`self` 的替换和别的操作写在同一块里、块里有两个 `replace self`，都报 X0032 |
| **RW2** 签名标记 | 直接写 `reweave` 或调用 `uses reweave` 的函数（隔几层也一样），签名没写 `uses reweave` 报 X0441；写了却没用到时按 types.md 8.2 的规则。和 `fire`、`pay` 一起写。接口成员写 `uses reweave` 报 X0443。`x tools` 的 `effects` 里有 `reweave` |
| **RW3** 能写在哪里 | 线的 `fn`、`tool`、`apply` 里能写。织入体、`during`、`act`（两个方向）、`draft`、lambda、字段的初始值、`migrate`、`together` 的各项、`undo` / `compensate` / `after quiet` 里报 X0442，经过函数调用也一样。文件顶层的函数、测试里报 X0170 |
| **RW4** `retire` 的名字 | 2026-12-23 起改成写线的全名，见 [K2-plugins-claude.md](K2-plugins-claude.md)。`replace 键` 从需求单 040 起能编译，见 [I2-replace-claude.md](I2-replace-claude.md) |
| **RW5** `last_failure` | `upgrade.last_failure()` 的类型是 `Option[String]`，织入体、工具、普通函数里都能调用，不需要签名标记 |
| **RW6** XIR | `host.reweave`、`host.reweave_error` 的参数和结果的类型不对报错；写在 `xir 0.1` 里报 X1013；打印后能读回来。带 `reweave` 的源码降级后单元通过 `x xir`；`--xir 0.1` 时报 X1101，不崩溃 |
| **RW7** `Unit` 的值 `()` | `ok(())`、`const u = ()`、作参数、作记录字段的值、放进列表；写进插值是 `()`；类型的位置要写 `Unit`，写成 `()` 报 X0020；没有返回值的函数里写 `return ()` 照旧报 X0320，直接写 `return` |

## 答疑

（开发者在这里回复对用例的异议。）
