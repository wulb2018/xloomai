# 诊断码怎么改

`x check --json` 每条一行，有 `code`、`line`、`col`、`message`、`hint`；`fix` 不是 `null` 时可以照它直接替换，`x check --fix` 会替你做（提示以 `did you mean` 开头的是猜的，不会自动改）。先看 `hint`，它多半已经写着 X 的写法，再查这里。

目录：1 改的顺序 · 2 写法 · 3 名字 · 4 类型 · 5 出错处理 · 6 效应 · 7 线 · 8 包、网络和测试 · 9 容易误判的几个

## 1　改的顺序

1. 先改 X00xx、X01xx、X02xx、X0301、X0302。这些没改完，后面的检查不会做，改完可能冒出一批新的错误，这是正常的。
2. X0012（缩进和大括号对不上）每个文件只报第一个。看它说的“第几行打开的块”，那里通常少了一个 `}`。
3. 同一个错误出现很多次时，先改一处，确认对了再改其余的。
4. 警告（X0460、X0482、X0483）不妨碍编译，但 X0460 往往是真的错误。

## 2　写法

| 码 | 怎么改 |
|---|---|
| X0001 | 代码里有中文标点或中文名字。换成英文的，中文只能写在字符串和注释里 |
| X0002 | 字符串没有结束。几行的文字用 `\\` 开头的写法 |
| X0003 | 没有这个转义。只有 `\n \t \r \0 \\ \" \'`、`\u{1F600}`、`\{...}`；Windows 路径的反斜杠写两个 |
| X0004、X0005 | 数字写错了。单位只有 `ns us ms s min h tok` |
| X0006 | 插值里不能写字符串。先 `const v = ...`，再写 `\{v}` |
| X0007 | `///` 要独占一行，放在声明上面。行尾的注释用 `//` |
| X0010 | 不能用制表符，每层缩进 4 个空格 |
| X0012 | 补上或删掉大括号；链式调用不能在 `.` 前换行 |
| X0013、X0014 | 括号没配对，或者到文件末尾还没关上 |
| X0020 | 看“遇到”的是什么：关键字当了名字；`{ return x }` 写在一行；`if` 表达式的分支里写了语句、`fire` 用在了表达式里；线的成员写了 `pub`（工具、线的函数都不写）；写了 `+=`；`match` 里写了 `1 \| 2` |
| X0021 | 去掉分号 |
| X0022 | `use` 都放到文件最前面 |
| X0024 | `else`、`otherwise` 要和前面的 `}` 在同一行 |
| X0025、X0028、X0029 | 写错了位置：方法写在文件顶层，不写在线里；`together` 写在函数、工具里；`hold` 只能写在线里 |
| X0031 | `after quiet` 的 `fire` 没有结果，去掉 `const 名字 =` |
| X0032 | 一个 `reweave` 块里只能是同一类：几个 `replace 键`，或者 `insert` 和 `retire` 混着写；`replace self` 单独写 |
| X0033 | `wait` 只有 `wait 时长` 和 `wait 膜.字段 != 旧值` 两种。等别的条件写循环 |
| X0034 | 套了 256 层以上，或者连着写了 10000 项以上：里面的部分先放进 `const` 或者单独的函数 |
| X0035 | `if` 用作值时，补上 `else { 值 }` |
| X0101、X0103 | 类型用 `UpperCamel`，其他用 `snake_case`，`choice` 的分支也是 |
| X0102 | 修改变量要写 `set` |
| X0120 | 泛型约束只有 `Eq`、`Order`、`Hash`、`Json` |
| X0201 | 两个以上参数时，每个都写名字 |
| X0301 | 加减和乘除、`and` 和 `or` 混用时加括号；`not (a == b)` |
| X0302 | `a < b and b < c` |
| X0901 | 在 `strand`、`interface`、`give`、`tool`、`pub` 声明上面加 `///` |
| X0903 | `///` 下面要紧跟声明。中间不要空行，也不要放在 `use`、`weave` 或语句上面 |
| X0902 | 文档里 `名字: 说明` 的名字不是参数。改名字，或者把冒号换成别的写法 |

## 3　名字

| 码 | 怎么改 |
|---|---|
| X0140 | 不能给别处的类型加方法，写成普通函数 |
| X0141 | 方法不能和字段同名 |
| X0160 | 没有这个模块。标准库写 `std.名字`，同一个包写 `包名.子目录` |
| X0161、X0163 | 两个 `use` 的称呼相同，用 `as` 换一个；同一个目录的文件不用 `use` |
| X0162、X0174 | 删掉没用到的 `use` 或局部名字；`match` 里写 `_` |
| X0170 | 没有这个名字，提示里有 X 的叫法。分支要写类型名：`Shape.empty`；没有 `print`，用 `log` |
| X0171 | 在那个声明前面加 `pub` |
| X0173 | 换个名字。常见的是局部名字和 `use` 的模块、线的字段或工具同名 |
| X0172 | 同一处有两个同名的声明。同一个目录的几个文件也算同一处；没有重载 |
| X0176 | `need`、`give` 的 `@版本` 要和接口的一样 |
| X0175 | 把类型、模块当成了值，或者反过来 |

## 4　类型

| 码 | 怎么改 |
|---|---|
| X0130 | 可能装不下，用 `narrow[T](x)` |
| X0202、X0203 | 对照签名补上或改正参数名 |
| X0204 | 记录字面量要写全部字段，`Option` 的也要写 `none` |
| X0310 | 补上缺的情况，或者加 `_ =>` |
| X0312 | 警告：这个分支走不到，前面的已经全接住了。删掉，或者挪到更宽的分支前面 |
| X0313 | `\|` 并列的各个模式要绑定同样的名字，用不到的写 `_` |
| X0314 | 记录的模式没写全字段：末尾加 `..`。或者一段是空的：小的写在前面 |
| X0311 | 模式和值的类型不符。`match` 里的分支一般不写类型名，几种错误有同名的分支时才写（`err(net.NetErr.closed)`）；字段按顺序写，不写字段名 |
| X0320 | 看“需要什么、写的是什么”。常见：忘了 `some(...)`、`ok(...)`；`match` 的大括号分支没有值 |
| X0321 | 数字装不下这个类型，或者小数写在了要整数的地方 |
| X0322 | 两边类型不同：先 `widen` 或 `narrow`。字符串拼接用插值 |
| X0323 | 写出类型：`var xs: List[String] = []`、`json.decode[T](s)` |
| X0324 | `0..10` 只能写在 `for ... in` 后面。判断范围写 `a <= x and x < b` |
| X0325 | 类型写错。`A \| B` 只能放在 `Result` 的第二个位置 |
| X0326 | 类型不能直接包含自己（`next: Option[Node]`、`add(a: Expr, b: Expr)` 都不行）。用列表：`next: List[Node]`、`add(parts: List[Expr])` |
| X0327 | 常量的值绕一圈又用到了自己，把其中一个写成具体的值 |
| X0328 | 限制写错了：数写 `in`，`String`、`Bytes`、`List` 写 `len`；小的在前面，至少要有一个值满足它；整数两头写整数 |
| X0329 | 值、类型或常量太大：多半是一层套一层、每层用两次。大的部分放进 `List`，中间的结果放进自己声明的记录；泛型函数调用自己时不要每次把参数再包一层 |
| X0330 | 没有这个字段或方法，提示里有 X 的叫法，没有提示再查 `stdlib.md`；`Map` 不能用下标 |
| X0331 | 函数不能当作值。lambda 只能直接写在 `map`、`filter`、`sorted_by` 这些列表方法里 |
| X0340 | 每条路都要 `return`；走不到的地方写 `fail("原因")` |
| X0360 | 类型不满足 `Eq`、`Order`、`Hash`、`Json` |
| X0409 | 工具的参数和结果要能变成 JSON：不能有接口、`json.Value`、`Option[Option[T]]` |
| X0711、X0712 | 要修改就用 `var`；参数不能改，先 `var y = x` |

## 5　出错处理

| 码 | 怎么改 |
|---|---|
| X0341 | `else` 块最后写 `return`、`fail`、`break` 或 `continue` |
| X0342 | `break`、`continue` 只能写在循环里，写了标签就要有这个标签的外层循环 |
| X0350 | 把这种错误加进签名：`Result[T, A \| B]`；或者用 `match` 换成自己的错误 |
| X0351 | 这个值不是 `Option` 或 `Result`，去掉 `?` 或 `else` |
| X0352 | 函数要返回 `Result` 才能对 `Result` 用 `?`，返回 `Option` 才能对 `Option` 用 `?` |
| X0353 | `Result` 没有处理：用 `?`、`match`、`else`，或者 `const r = ...` 再判断 |

## 6　效应

| 码 | 怎么改 |
|---|---|
| X0410 | `fire` 后面另起一行写 `compensate none` 或补救动作 |
| X0411 | 调用 `uses fire` 的函数要写 `fire`，自己写的函数也一样；反过来，普通函数前面不要写 |
| X0420、X0421 | `pay f(...) within 2000tok, 8s` |
| X0422 | `within` 后面写一个时长、一个 token 数，或者各一个 |
| X0402 | `undo` 只能跟在 `do 普通函数(...)` 后面 |
| X0404 | `require` 只能写在 `trial` 里 |
| X0440 | 调用 `act` 要写 `do`；`do ... undo` 前面的要是普通函数 |
| X0441 | 在签名后面加 `uses fire`、`uses pay` 或 `uses reweave` |
| X0442 | 这里不能有效应：`weave`、`during`、`act`、lambda。挪到工具或函数里 |
| X0443 | 接口的成员不能写 `uses reweave`，由主控线自己的工具来换 |
| X0444 | `replace` 后面的键要写成 `need 键: 接口@版本 optional` |
| X0431、X0432 | `together` 里两项同名；`limit` 不是正数 |
| X0430 | `together` 的各项不能改外面的变量，先收集结果再写 |

## 7　线

| 码 | 怎么改 |
|---|---|
| X0023 | 线不写 `pub` |
| X0177 | `self` 只能写在线里 |
| X0403、X0406、X0407 | `draft`、`apply` 直接写在工具里，各一个；返回类型写 `Preview[T]` |
| X0405 | `<~` 左边写 `依赖.字段` |
| X0408 | 一根线只有一个 `weave` 块，合成一个 |
| X0412–X0414、X1103 | `migrate` 的名字要是 `keep`，来源类型的字段要和现在不同，里面不能用线的字段 |
| X0450 | 接口的成员没有实现全，或者签名不一样。参数的名字、顺序、类型、返回类型、`uses` 都要照抄 |
| X0451 | 可选依赖只能用在 `during 键 { }` 里 |
| X0452 | `during` 只能直接写在线、`weave` 或另一个 `during` 里 |
| X0453 | 依赖不能当作值传递，只能写 `依赖.成员(...)` |
| X0454 | 接口的成员不能有泛型参数，写成具体的类型 |
| X0455 | 写了 `many` 的依赖只能写在 `for f in 依赖 { }` 里，`f` 只能在循环里当场调用 `fn` 成员；不和 `optional` 一起写，也不用在膜和标准库的接口上 |
| X0460 | 警告：等待之后要重新读字段，或者用 `hold` |
| X0610、X0611 | `read` 的字段不能写；共享内存的字段用 `<~` 写，一次写整个字段 |
| X0612–X0614 | 膜的字段只能是数字、`Bool` 和它们组成的记录，不带范围；`at` 要对齐，不能重叠 |
| X0615 | 只能写 `wait 依赖.字段 != 旧值`，字段是数字或 `Bool` |
| X0820 | 启动时报：两根线写同一个膜字段。只留一根，或者膜里写 `write layered` |
| X0821 | 启动时报：两根线用了同一个没写 `commutes` 的 `act`。见 `strands.md` 第 3 节 |
| X0710 | 存进字段时写 `copy(...)`。`copy` 要包在最外面 |
| X0713 | `resource` 直接绑定 `files.open(path)?`、 `live.open(req)?`，或用 `fire`、`?` 和 `compensate` 打开 Live 或 Socket。已有编号不能转成资源 |
| X0714 | 引用或编号只传给打开它的依赖。不要复制到字段、传给辅助函数、捕获或序列化。另取普通数据再传 |
| X0715 | 关闭后不能继续使用。检查未返回的分支和能回到循环头的路径 |
| X0716 | `interface Name @1 resource` 只写本地 fn。open 返回 Result[H, E]，H 为 distinct I64。其余成员首参 id: H。close 只有 id，无效应，返回 Unit。其它位置禁止嵌套 H |

## 8　包、网络和测试

| 码 | 怎么改 |
|---|---|
| X0150 | `x.pack` 写错了，对照 `network.md` 和 `apps.md` |
| X0151 | 依赖的路径、名字或版本不对；git 依赖先运行一次 `x build` |
| X0152 | 两个包互相依赖。把共用的部分拆成第三个包 |
| X0153 | 有 `.x` 文件的目录名用小写加下划线 |
| X0164 | `native fn` 只有标准库能写 |
| X0480 | 要用 `net.Http`、`net.Live`、`net.Socket`，先建包，并在 `x.pack` 写 `allow net "主机:443"` |
| X0481 | `listen ... to 线名.键`：键要是 `give` 的 `net.Handler@1` |
| X0482 | 警告：依赖包里的 `listen` 不生效，写到根包的 `x.pack` 里 |
| X0483 | 在根包写 `allow key "名字" for 依赖包` |
| X0484 | `start 线名.工具`：本包里唯一的线，工具只有一个 `List[String]` 参数，返回空、`I64`、`Result[Unit, E]` 或 `Result[I64, E]` |
| X0026、X0027、X0030 | `test`、`expect`、`weave 线名` 只能写在 `_test.x` 里 |
| X0470 | `weave ... as 键` 的线要正好有一个 `give` |
| X0473 | `use std.testing` 只能写在 `_test.x` 里 |
| X0474 | 不要在 `together` 里织入、拆出 |
| X0471 | 句柄上没有这个工具或 `give` 键，或者 `h.键` 后面没有接着调用 |
| X0490–X0492 | `remote` 接口只能有 `fn`，不能 `uses pay`；没有 `Preview`；范围限制只写在参数的最外层（`apps.md` 第 7 节） |
| X1101 | 语法对，但是编译还不支持，换一种写法 |
| X10xx | 编译器自己的错误，不是你的代码写错了。换一种写法绕开，并告诉用户 |

## 9　容易误判的几个

**X0710：存进字段要复制。**

```x 错误 X0710
/// 名字。
strand Names @1 {
    keep last: String = ""

    /// 记住。
    tool remember(name: String) {
        set last = name
    }
}
```

改成 `set last = copy(name)`。

**X0460：等待之前读，等待之后写。**

```x 错误 X0460
/// 价格。
interface Price @1 {
    /// 现在的价格。
    fn now() -> I64
}

/// 账户。
strand Account @1 {
    need price: Price@1
    keep money: I64 = 100

    /// 买一件。
    tool buy() -> I64 {
        const before = money
        const cost = price.now()
        set money = before - cost
        return money
    }
}
```

改成 `set money = money - cost`，去掉 `before`。

**X0173：和模块同名。**

```x 错误 X0173 X0162
use std.text

fn first_line(text: String) -> String {
    return text.split("\n").first().unwrap_or("")
}
```

参数改名为 `body`；没有用到 `std.text` 的函数时，删掉 `use`。

**X0320：大括号的分支没有值。**

```x 错误 X0320
fn size(n: Option[I64]) -> I64 {
    return match n {
        some(v) => {
            log("有")
            v
        }
        none => 0
    }
}
```

在分支里 `return v`，并把前面的 `return` 去掉、`none` 也写成 `return 0` 的大括号。

**X0411：调用自己的函数也要写 `fire`。**

```x 错误 X0411
/// 消息。
interface Chat @1 {
    /// 发一条。
    fn post(line: String) uses fire
}

/// 播报。
strand Caster @1 {
    need chat: Chat@1

    /// 播报两遍。
    tool cast(line: String) uses fire {
        twice(line)
    }

    fn twice(line: String) uses fire {
        for i in 0..2 {
            fire chat.post(line)
                compensate none
        }
    }
}
```

改成 `fire twice(line)` 换行 `compensate none`。
