# T7 自动检查 `act` 的撤销（语言侧）的测试范围

规范：[testing.md](../../spec/testing.md) 5.1，[xir.md](../../spec/xir.md) 6.3a、14.5。

都归测试员 A。测试宿主已经做好（9bdc4d4，093 回单），UN1–UN8 都可以测。线 `do` 自己的 `act` 不查（testing.md 5.1）。

| 编号 | 范围和判定 |
|---|---|
| UN1 | 撤销检查：`backward` 少减、多减、加减写反、撤错了列表的项，测试失败，`reason` 是 `undo`，说明里有线的全名、字段、原来的值和撤销以后的值；写对的通过。测试直接调用的、别的线在织入体和工具里 `do` 的，都查得到 |
| UN2 | 交换检查：写了 `commutes`、`backward` 把旧值整个写回去，做两次以上时失败，`reason` 是 `commutes`；只做一次、没写 `commutes` 的不查；两根线各做一次也查得到 |
| UN3 | 不误报：只增不减的编号和次数（`backward` 没提到）；工具、`give` 的 `fn`、`during` 也会改的字段；整个换掉的记录；小数加减几次以后差一点点；`Map` 先后不同；`spec/examples` 和标准库里的 `act` |
| UN4 | 路径写到哪一层：`set st.value`、`set items[i].n`、`items.push` / `items.pop`；一个字段对、另一个字段错时只说错的那个 |
| UN5 | 换一种次序以后测试自己通不过（`expect` 不成立、工具失败）：`reason` 是 `commutes`，说出后来失败的原因 |
| UN6 | 测试本来就失败时不再查；提前 `testing.remove` 的线也查；同一根线用 `as` 织入两份，分别查 |
| UN7 | XIR：`field` 行读入再打印不变；`xir 0.1` 里报 X1013；名字重复报 X1011；没有对齐、超出状态区、类型不在类型表里报 X1010；`x build`、`x lower` 的结果里没有 `field` 行 |
| UN8 | 以前的测试结果不变，用时没有明显变长；`x test --json` 每个测试仍然只有一行 |

## 开发者已经跑过的检查

- `compiler/sema/src/undo.rs`、`compiler/cli/src/undone.rs`、`compiler/xir/src/lib.rs` 里的单元测试：UN3、UN4、UN7 的主要情况。
- 用一个假的测试宿主（只打印约定的 JSON）走过 `x test`：两种失败、换次序以后通不过，说明都对。真的宿主上试过一根线：多减 1、整个写回旧值各报一种失败，写对的通过。

## 答疑

（开发者在这里回复对用例的异议。）
