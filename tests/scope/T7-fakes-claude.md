# T7 现成的假的提供方（语言侧）的测试范围

规范：[testing.md](../../spec/testing.md) 3.1、3.3、4.1，[types.md](../../spec/types.md) 6.1、7.1，[fs.md](../../spec/fs.md)。都用 `x test` 测，Windows 和 Linux 都要测。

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

| FK13 | `weave 线 as 键`：同一根假线用两个键织入两份，各有各的状态；先织入用它的线、后织入假线；和不写 `as` 的混用；提前 `testing.remove` 再用同一个键织入；两根线用同一个键时第二根织入失败，说出是哪两根线 |
| FK14 | 草稿（3.3）：调用返回 `Preview[T]` 的工具得到 `testing.Draft[T]`，`value` 对，`apply` 没有执行；`approve()` 以后做成了。`T` 是数、文字、记录、列表、`Option`、`Unit` 时都对；参数的限制照样检查 |
| FK15 | `approve()` 的失败：`apply` 里的 `?` 遇到错误得到 `failed(原因)`，做过的 `do`、`act` 已经撤销；提交两次、线拆出以后得到 `gone`；`apply` 断线时测试失败，说出哪一行 |
| FK16 | 同时有几份草稿，按不同的顺序提交；出草稿以后修改传进去的列表，不影响提交；没有提交的草稿不算残留；草稿可以传给测试文件里的函数；拆出线以后 `value` 还能读 |
| FK17 | 草稿的诊断：把草稿直接和内容比较、当成内容传给函数，报 X0322、X0320，提示写 `.value`；没写 `use std.testing` 时也能调用和提交；`draft` 会等待的工具（调用别的线、`wait`）也能测 |

FK14–FK17 真正运行要等宿主侧（需求单 075 的 B），做好以前运行时说“未知宿主操作”，先只测 FK17 的诊断。

## 开发者已经跑过的检查

- `compiler/cli/tests/std/fakes_test.x`（`cargo test -p x --test std` 会跑）：FK1–FK7 的主要情况，返回的错误是照着 `fs.md` 写的，没有和真的文件夹逐条对过。
- 手册和 `skills/x-lang` 里的例子都用 `x test` 跑过。
- 普通的测试没有变慢：只有测试织入了哪根假线，才编译哪根（一个最小的测试文件 0.28 秒，和以前一样）。

## 答疑

（开发者在这里回复对用例的异议。）

**X0472 停用了，请改一个旧用例。** `tests/tester_a/tests/t4_test_a.rs` 里写着“直接调用 Preview 工具应报 X0472”。现在这种工具可以在测试里调用（3.3），调用本身不再报错。请去掉这一条断言，用例里的 `const p = h.prev()` 也从报错的那个文件里拿走。改好以前留了一个临时的例外：把草稿整个写进文字插值（那个用例的 `\{p}`）时仍报 X0472，所以它现在还是通过的，但测到的已经不是原来的意思。改好以后告诉语言会话，把例外删掉。
