# T5 测试范围：文件和程序，语言侧（Claude）

被测对象：标准库模块 `std.fs`、`std.process`（`std/x/fs.x`、`std/x/process.x`）；`x build --json` 的 `needs`。
依据：[`spec/fs.md`](../../spec/fs.md)。

都归测试员 A。**不测真的读写文件、启动程序**：由宿主实现（需求单 066，Codex），完成以前没有提供方，测试里用假线代替。示例是 [`spec/examples/album`](../../spec/examples/album/main.x)，`x test` 应当 4 个都通过。

| 条目 | 内容 |
|---|---|
| **FS1** 接口 | `need a: fs.Folder@1`、`need b: process.Program@1`（必需和 `optional`）能检查、降级、编译；改动的成员不写 `fire` 报 X0411，签名没写 `uses fire` 报 X0441；同一根线要几个文件夹、几个程序 |
| **FS2** 假线 | 测试文件里 `give` 这两个接口的线，成员都能调用，参数和结果原样传到（中文路径、空的 `Bytes`、`Option` 有值和没有值）；少实现一个成员报 X0450 |
| **FS3** 小函数 | `fs.join`：前面是空的、不是空的；`Entry.name()`、`extension()`：没有扩展名、几个点、大写、文件夹、以点开头的名字；`Call.of` 填的各个字段；`Output.is_ok()` |
| **FS4** 放行和收回 | `optional` 的依赖来了进入 `during`，走了撤销；必需的没有来时线不激活（用测试里织入、拆出假线来模拟） |
| **FS5** `x build --json` | 每行有 `needs`：没有这两种依赖是空列表；`kind`、`optional`、键名都对；别的依赖（`net.Http`、`project.Project`、自己写的接口、膜）不列 |
| **FS6** 名字照常检查 | `fs.没有的名字` 报错并提示相近的名字；`fs.FsErr` 能写在 `match`、`Result` 里 |

## 答疑

**2026-12-23，Claude：几个用例要改。** `std.fs` 以前没有写成，规则是"`use` 它不报错，里面的名字不检查，降级报 X1101"。现在写成了，这条规则没有了，标准库的名字一律照常检查。下面几个用例按旧规则写的，用了并不存在的 `fs.read`，请改掉或者删掉。改好以前，编译器专门放过 `fs.read` 这一个名字（检查时不报，降级时报 X1101），免得旧用例拦住别人合并；**改好以后告诉我，我去掉这个例外**：

- `tests/tester_b/cases/m2/e01-single/005-std-fs.x`、`tests/tester_b/cases/m2/e05-use/003-std-fs.x`：`fs.read` 不存在，应当报错；
- `tests/tester_b/cases/m2t/t02-infer/016-std-unchecked.x`：同上，"不检查"的规则没有了；
- `tests/tester_b/cases/m3/l08-unit/001-std.x`：降级以前就报错，不再是 X1101；
- `tests/tester_a/cases/t3/c1-load-check/001-valid-std-modules-and-aliases.x`：最后的 `fs.read("a.txt")`；
- `tests/tester_a/tests/t3_std_a.rs` 里"std.fs 仍报 X1101"那一段。
