# T7 现成的假的提供方（语言侧）的测试范围

规范：[testing.md](../../spec/testing.md) 3.1、4.1，[types.md](../../spec/types.md) 6.1、7.1，[fs.md](../../spec/fs.md)。都用 `x test` 测，Windows 和 Linux 都要测。

| 编号 | 范围和判定 |
|---|---|
| FK1 | `testing.FakeFolder` 的读：`put`、`put_bytes` 放进去的文件，用 `Folder` 接口的每个读的方法看，结果和真的文件夹一样（可以同一段代码用 `xhost --allow-folder` 对一遍）。文字开头有 BOM、不是 UTF-8、文件太大时也一样 |
| FK2 | `FakeFolder` 的写：写、接上、移动、删除、建目录，之后 `content`、`paths` 和接口读到的一致。目标已经有了、上一层没有、删不空的目录，返回的错误和真的一样 |
| FK3 | `FakeFolder` 的路径：`..`、绝对路径、反斜杠、Windows 的保留名、空的路径，被拒绝的和真的一样 |
| FK4 | `read_only()` 以后写的都是 `denied`，读照常；`fail_next(why)` 只影响下一次 |
| FK5 | `testing.FakeProgram`：结果按准备的顺序给；`answer_failure`、`fail_next`；没有准备时返回 `failed`，写明第几次；`calls()` 里参数、输入都对 |
| FK6 | `testing.FakeHttp`：按网址里的一段配对，后准备的优先；`refuse`；没有准备的是 `refused`；`requests()` 记下方法、网址、头和内容；`read` 只收 GET、HEAD |
| FK7 | `slow_down` 和请求的 `timeout`：虚拟时钟走的时间对，超时返回 `timeout`；`together` 里几个请求同时等 |
| FK8 | 每个测试各有一份：上一个测试放的文件、准备的回答，下一个测试看不到 |
| FK9 | 测试里的 `?`：`Result` 是错误、`Option` 是 `none` 时测试失败，说出是什么错误；写在 `together` 的一行里也一样；后面的语句不执行，织入的线照常拆出 |
| FK10 | 诊断：别的模块的线在测试文件里可以织入（不用 `pub`），在别的文件里用是 X0171；`std.testing` 在测试文件以外是 X0473；`weave 线 as 键` 的线没有 `give` 或者有几个时是 X0470 |
| FK11 | `x fmt`：`weave 线 as 键` 的空格；`x check --json`、`x lsp` 补全 `testing.` 后面列得出三根假线 |
| FK12 | 以前的写法不变：测试文件里自己写的假线、`call_json`、`remove` |

`weave 线 as 键` 真正换名字要等宿主侧（需求单 075 的 A），做好以前会报“已由……提供”或者“缺少依赖”，先不测。

## 开发者已经跑过的检查

- `compiler/cli/tests/std/fakes_test.x`（`cargo test -p x --test std` 会跑）：FK1–FK7 的主要情况，返回的错误是照着 `fs.md` 写的，没有和真的文件夹逐条对过。
- 手册和 `skills/x-lang` 里的例子都用 `x test` 跑过。
- 普通的测试没有变慢：只有测试织入了哪根假线，才编译哪根（一个最小的测试文件 0.28 秒，和以前一样）。

## 答疑

（开发者在这里回复对用例的异议。）
