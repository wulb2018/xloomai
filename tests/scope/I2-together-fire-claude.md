# 测试范围：`together` 里的 `fire`，以及两个旧缺陷的修复（I2，语言侧）

都归测试员 A。规范：[grammar.md](../../spec/grammar.md) 6.7、[types.md](../../spec/types.md) 8.4、[concurrency.md](../../spec/concurrency.md) 第 7 节、[modules.md](../../spec/modules.md) 第 6 节。例子：`spec/examples/panel.x`。

## 新写法

| 条目 | 内容 |
|---|---|
| **TF1** 语法 | 两种 `together` 的一项都能写 `fire 调用 compensate 补救`，`compensate none` 也行；`fire f()?`、`fire pay f() within …`、调用自己的 `uses fire` 函数都行；和普通表达式的项混着写 |
| **TF2** 语法错误 | 漏写 `compensate`（X0410）；带 `after quiet`（X0031）；放进括号、参数、二元运算、`match` 单行分支、记录字段、列表（X0020，提示说明该怎么写）；线的成员写 `pub`（X0020，提示去掉） |
| **TF3** 类型 | 一项的类型是调用的结果，写了 `?` 是 `?` 以后的；没写 `?` 的 `Result` 不报 X0353；函数没写 `uses fire` 报 X0441；`fire` 后面是普通函数报 X0411；补救动作里 `it` 的类型正确；在 `draft`、`act`、`weave`、`during`、lambda 里报 X0442 |
| **TF4** 排版 | `compensate` 排到下一行、多缩进一层；再排一次不变 |
| **TF5** 运行：同时 | 几项各等一秒，总共一秒；`limit 2` 时四项两秒；结果的顺序和列表一样；各项的成功、失败互不影响（没写 `?`） |
| **TF6** 运行：失败 | 一项的 `?` 遇到 `err`：没做完的取消；已经做完的按相反顺序执行补偿，补偿拿到的 `it` 是那一项的结果；错误交给调用者。某一项 `fail` 时整根线断线，补偿照样执行。全部成功时不补偿 |
| **TF7** 其他 | 编辑器里 `compensate` 后面的 `it` 能显示类型；跨进程、跨机器的依赖也能这样同时调用 |

## 旧缺陷

| 条目 | 内容 |
|---|---|
| **TF8** `it` 变空 | `fire f()? compensate g(it)`：以前只要写了 `?`，补偿拿到的 `it` 就是空值（空字符串、0），不报错。`trial` 失败、织入失败、拆出、`together` 失败四种回滚都要测；`it` 是字符串、整数、记录、列表、选择类型都要测 |
| **TF9** 名字变空 | `const x = fire f()?` 之后，在 `together` 的项、`pay` 的调用、`undo`、`compensate`、`after quiet` 里用 `x`，值要正确 |
| **TF10** 别处有错 | 包里 `a.x` 没有错误、`b.x` 有错误（名字错误、类型错误各一）：`x check a.x` 照旧没有错误；`x lower a.x`、`x build a.x`、`x tools a.x`、`x test` 要报出 `b.x` 的错误并停下，退出码不是 0，不产出文件。依赖的依赖有错误时也一样。以前会悄悄产出错的代码（函数都返回 0） |

## 答疑

（开发者在这里回复对用例的异议。）
