# X 语言规范 · 文法

版本：v0.3 草案（2026-12-19）　适用于第一版编译器（阶段 1）。

v0.3 相对 v0.2 的变化（排期 W1，含义见 [concurrency.md](concurrency.md)）：

- `hold` 块：块里等待时不让别的调用进来（6.3）；新增保留字 `hold`（2.4）；
- 新增诊断码 X0029（语法）；
- `together` 的运行时含义移到 concurrency.md 第 7 节（6.7）。

2026-12-22（排期 I2）：`wait 膜.字段 != 旧值 [within 时长]`（6.5，X0033）；`reweave { replace self with 路径 }` 是有结果的表达式，效应标记 `uses reweave`（6.4、5.6，X0032、X0443）；`replace`、`retire` 后面的名字要是本线的依赖（X0170）；`Unit` 的值写成 `()`（6.5 的 `Primary`）。同日（需求单 040）：`reweave { replace 键 with 路径 }` 也是有结果的表达式（6.4，X0032、X0444）。

2026-12-23（排期 K2）：上下文词 `many`，写在 `need`、`give` 的接口后面（5.3、5.9，X0455）；`reweave { insert 路径 }`、`reweave { retire 全名 }` 从语句改成有结果的表达式，`retire` 后面从依赖的键改成线的全名（6.4，X0032）。

2026-12-22（排期 N2）：接口的 `remote` 标记和上下文词 `remote`（5.4、2.4）；接口成员不能带泛型参数（X0454）。

2026-12-21（排期 N1）：`const 名字 = fire ...` 取 fire 的结果（6.2、6.4，X0031）；`x.pack` 的 `allow net`、`listen`（第 8 节）。2026-12-22（排期 I2）：`x.pack` 的 `allow key`（第 8 节）；`together` 的一项可以是 `fire`（6.7）。

2026-12-21（排期 T4）：测试体里的 `weave 线名`（5.11、6.x 的 `Primary`），X0030。

2026-12-20（排期 K1）：`migrate` 改成 `migrate 名字 from 类型 as old`，先写要迁移的 `keep` 的名字，旧类型不再写版本号（5.3，types.md 9.5）。

v0.2 相对 v0.1 的变化：

- 方法：带接收者的函数 `fn (p: Point) dist(...)`，以及类型上的函数 `fn Point.origin()`（5.6）；
- 单元测试：`_test.x` 测试文件、`test` 块（5.11）、`expect` 语句（6.2）；
- `together` 块：几件事同时进行（6.7）；
- 新增保留字 `expect`、`test`、`together`，新增上下文词 `limit`（2.4）；
- 新增诊断码：X0025–X0028、X0431（语法）；X0140、X0141、X0430、X0711（语义）。

本文是 X 文法的**唯一权威定义**。模块、`use` 和名字解析见 [modules.md](modules.md)，类型与效应检查见 [types.md](types.md)。编译器前端（`compiler/syntax`）必须与本文一致；两者不一致时，以本文为准，并修正前端。诊断码的含义见 [diagnostics.md](diagnostics.md)，完整示例见 [examples/](examples/)。

---

## 1　记法

| 写法 | 含义 |
|---|---|
| `"kw"` | 原样出现的关键字或符号 |
| `A B` | A 后面紧跟 B |
| `A \| B` | A 或 B |
| `[ A ]` | A 可有可无 |
| `{ A }` | A 出现零次或多次 |
| `( A )` | 分组 |
| `NL` | 逻辑换行（第 3 节） |
| `IDENT`、`INT`、`FLOAT`、`QTY`、`STR`、`CHAR`、`MSTR`、`DOC` | 词法单元（第 2 节） |

---

## 2　词法

### 2.1　源文件

- 源文件扩展名为 `.x`，编码为 UTF-8。
- 文件名以 `_test.x` 结尾的是**测试文件**。只有测试文件里能写 `test` 块（5.11）；除此之外，测试文件的文法和普通源文件相同。
- 换行符可以是 LF 或 CRLF。
- 制表符只能出现在字符串和注释里，出现在其他任何地方都会报 `X0010`。

### 2.2　注释与文档注释

```
// 普通注释：到行尾为止，只给人看
/// 文档注释：独占一行，属于紧随其后的声明
```

- 以 `//` 开头、但不是恰好三个斜杠的，都是普通注释（`////` 也算普通注释）。普通注释可以写在行尾。
- `///` 必须独占一行，前面只能有空格，否则报 `X0007`。去掉 `///` 和其后的一个空格，剩下的就是文档文本，词法单元记作 `DOC`。
- 文档注释的规则见第 7 节。

### 2.3　标识符

```
IDENT = ( 字母 | "_" ) { 字母 | 数字 | "_" }      // 字母只限 A–Z、a–z
```

- 标识符只能由 ASCII 字符组成。在字符串和注释以外出现非 ASCII 字符，报 `X0001`。
- 单独一个 `_` 是通配符（只能用在模式里），不是普通名字。

**命名风格是文法的一部分。** 风格不对，报 `X0101` 或 `X0103`：

| 种类 | 风格 | 例子 |
|---|---|---|
| 类型、接口、记录、选择、膜、线、区分类型、泛型参数 | `UpperCamel`：大写字母开头，不含下划线 | `Canvas`、`ReadErr`、`I64`、`T` |
| 变量、常量、函数、字段、参数、依赖键、选择的分支、模块 | `snake_case`：小写字母开头，只含小写字母、数字和下划线 | `layer`、`load_config`、`not_found` |

后面多处要靠这条规则区分"类型"和"值"（例如记录字面量，见 6.6）。

### 2.4　关键字

以下单词是保留字，不能用作名字：

```
act after and apply as backward break choice commutes compensate const
continue distinct do draft during else expect false fire fn for forward from
give hold if in interface keep match membrane migrate need not optional or
otherwise pay provide pub record require return reweave self set strand test
together tool trial true undo unweave use uses var view wait weave while
within
```

以下单词只在特定位置有特殊含义，其他地方可以当普通名字使用（称为**上下文词**）：

| 上下文词 | 出现的位置 |
|---|---|
| `field` `at` `read` `write` `layered` `shared` | 膜（5.7） |
| `len` | 范围类型（5.10） |
| `native` | 标准库里的 `native fn`（[std.md](std.md) 第 1 节） |
| `quiet` | `fire ... after quiet`（6.4） |
| `none` | `fire ... compensate none`（6.4） |
| `replace` `with` `retire` `insert` | `reweave` 块（6.4） |
| `limit` | `together for ... limit N`（6.7） |
| `resource` | `interface 名字 @N resource`（5.4）和块内的 `resource 名字 = ...`（6.2），其它位置仍可作名字 |
| `remote` | `interface 名字 @N remote`（5.4） |
| `many` | `need`、`give` 的接口后面（5.3） |

### 2.5　字面量

**整数 `INT`**

```
INT = 十进制 | "0x" 十六进制位 { 十六进制位 | "_" } | "0b" ("0"|"1") { "0" | "1" | "_" }
十进制 = 数字 { 数字 | "_" }
```

- 可以用下划线分隔数字，例如 `1_000_000`；但下划线不能出现在末尾，否则报 `X0004`。

**浮点数 `FLOAT`**

```
FLOAT = 十进制 "." 十进制 [ 指数 ] | 十进制 指数
指数  = ( "e" | "E" ) [ "+" | "-" ] 十进制
```

- 小数点后面必须有数字。因此 `1..5` 会被读成 `1`、`..`、`5`。

**量 `QTY`**

十进制整数或浮点数**紧跟**单位后缀，中间不能有空格：

| 类型 | 后缀 |
|---|---|
| `Duration`（时长） | `ns` `us` `ms` `s` `min` `h` |
| `Tokens`（token 数） | `tok` |

- 例如 `100ms`、`2.5s`、`2000tok`。
- 数字后面紧跟其他字母，报 `X0005`。
- 十六进制和二进制数不能带后缀。

**字符串 `STR`**

单行，用双引号括起来。支持以下转义：

| 转义 | 含义 |
|---|---|
| `\n` `\r` `\t` `\0` | 换行、回车、制表、空字符 |
| `\\` `\"` `\'` | 反斜杠、双引号、单引号 |
| `\u{1F600}` | 按码点写出的 Unicode 字符 |
| `\{ 表达式 }` | **插值**：把表达式的值插进字符串 |

- 其他转义报 `X0003`。
- 字符串在行尾仍未结束，报 `X0002`。
- 插值里的表达式不能再含字符串字面量，否则报 `X0006`。

**字符 `CHAR`**

用单引号括起一个字符，转义规则同字符串（插值除外），例如 `'x'`、`'\n'`。

**多行字符串 `MSTR`**

由连续若干行组成，每行去掉缩进后都以 `\\` 开头：

```x
const query =
    \\SELECT name
    \\FROM users
```

- 每行 `\\` 之后的部分原样保留，不处理转义，也不支持插值。
- 各行之间用 `\n` 连接，最后一行末尾不加 `\n`。
- 多行字符串的第一行接在上一行末尾，算作同一个逻辑行（见第 3 节）。

### 2.6　符号

```
{ } ( ) [ ] , : . => -> = == != < <= > >= + - * / % & | ^ ~ << >> <~ ? .. ..= @
```

- X 不使用分号。写了 `;`，报 `X0021`。
- `&`、`^`、`<<`、`>>` 只能跟在一个值后面，`~` 只能写在一个值前面。写成别的语言里的取地址 `&x`、指针 `^T`、`&&`，报 `X0001` 并说明该怎么写。

---

## 3　逻辑行

X 不用分号结束语句，而是靠**换行**。词法器在每个逻辑行末尾产生一个 `NL`，规则如下：

1. 在圆括号 `( )` 或方括号 `[ ]` 之内，换行会被忽略。所以参数列表和列表字面量可以折成多行。
2. 下一行去掉缩进后，如果以续接词 `compensate`、`after` 或多行字符串的 `\\` 开头，那么它和上一行属于同一个逻辑行。
3. 大括号 `{ }` 之内的换行**不会**被忽略，因为块里的每个语句都以换行结束。
4. 空行和只有普通注释的行不产生 `NL`；连续的多个 `NL` 视为一个。

此外：`else`、`otherwise` 必须和前一个块的 `}` 写在同一行（`} else {`）。另起一行写，报 `X0024`。

---

## 4　布局规则：缩进必须与大括号一致

程序结构**只由大括号决定**，缩进不参与语法分析。但缩进必须和大括号一致，否则报错。这样，漏写或多写大括号时，编译器能精确指出是哪个块出了问题。

记 *D* 为某一行开头之前，已经打开、尚未关闭的 `{` 的个数。下面的规则适用于每一个"含有词法单元的行"（包括文档注释行；空行和只有普通注释的行不检查）：

| 这一行的情况 | 要求的缩进（空格数） |
|---|---|
| 第一个词法单元是 `}` | 恰好 4 ×（*D* − 1）。它的 `{` 写在 `( )` 或 `[ ]` 之内时，至少 4 ×（*D* − 1） |
| 是续接行（规则 2：以 `compensate` / `after` / `\\` 开头） | 大于 4 × *D* |
| 这一行开始时位于 `( )` 或 `[ ]` 之内 | 至少 4 × *D* |
| 其他行 | 恰好 4 × *D* |

违反规则时报 `X0012`，并按以下方式定位：

- **缩进比要求的浅：** 找出最内层那个"本应在这一行之前关闭"的 `{`，报告它所在的行，例如：*第 9 行的缩进表明第 3 行打开的块应在此之前结束，但缺少 `}`*。
- **缩进比要求的深：** 报告要求的空格数和实际的空格数，并提示"是否多写了缩进，或少写了 `{`"。

另外两种大括号错误：

- 括号配对错误（例如用 `)` 去关 `{`，或没有可以关闭的括号），报 `X0013`。
- 文件结束时还有没关上的 `{`，报 `X0014`，指出打开它的那一行。

一个缩进错误往往会让后面所有行都跟着"错"，所以每个文件只报告**第一个**布局错误。只要有词法错误或布局错误，就不再做语法分析。

用格式化器（`x fmt`，[format.md](format.md)）整理过的代码总能通过这项检查。

---

## 5　声明

### 5.1　文件

```
File      = { NL } { Use } { Item } EOF
Use       = "use" ModPath [ "as" IDENT ] NL
ModPath   = IDENT { "." IDENT }
Item      = { DOC NL } [ "pub" ] ItemBody
ItemBody  = Strand | Interface | Record | Choice | Distinct | Membrane | Fn | Act | ConstDecl | Test
```

- `use` 只能写在文件开头，写在声明之后报 `X0022`。
- 线不能加 `pub`（报 `X0023`），因为线是通过 `need` / `give` 被使用的，不是通过 `use`。测试文件里可以直接写别的模块的线（`weave counter.Counter`，[testing.md](testing.md) 3.1），别的文件里写报 `X0171`。
- `use` 不允许通配，`use a.*` 写不出来，因为 `*` 不能出现在模块路径里。

### 5.2　版本号

```
Version   = "@" INT
IfaceRef  = TypePath "@" INT          // 例如 Canvas@1、acme_canvas.Canvas@1
```

`@` 两边的空格不影响含义：`Canvas@1` 和 `Canvas @1` 相同。格式化器在声明处写成 `Canvas @1`，在引用处写成 `Canvas@1`。

### 5.3　线

```
Strand       = "strand" IDENT Version Body(StrandMember)
Body(M)      = "{" NL { { DOC NL } M } "}" NL
StrandMember = Need | Give | Keep | FieldVar | ConstDecl | Weave | During
             | Fn | Act | Tool | Migrate
Need         = "need" IDENT ":" IfaceRef [ "optional" | "many" ] NL
Give         = "give" IDENT ":" IfaceRef [ "many" ] NL
Keep         = "keep" IDENT ":" Type [ Version ] "=" Expr NL
FieldVar     = "var" IDENT ":" Type "=" Expr NL
Weave        = "weave" Block NL
Migrate      = "migrate" IDENT "from" Type "as" IDENT Block NL
```

- 线的字段（`var`）必须写出类型。
- `migrate` 后面先写要迁移的 `keep` 的名字，再写旧版本的类型（[types.md](types.md) 9.5）。
- 一根线最多只能有一个 `weave` 块（报 `X0408`）。

### 5.4　接口

```
Interface   = "interface" IDENT Version [ "remote" | "resource" ] Body(IfaceMember)
IfaceMember = FnSig NL | ActSig NL
```

接口里的 `fn` 和 `act` 都只有签名，没有函数体，也不能带泛型参数（X0454）：接口是两根线之间的边界，双方分开编译，不知道对方会用哪些类型。

`remote` 表示这个接口能跨机器使用，成员和类型有额外的要求（[remote.md](remote.md) 第 2 节）。

`resource` 声明本地资源接口，不能与 `remote` 并用。成员须符合[资源规则](types.md)第 7.3 节。它不改变成员的二进制布局。

### 5.5　记录、选择、区分类型

```
Record    = "record" IDENT [ Generics ] [ Version ] Body(RecField)
RecField  = [ "private" ] IDENT ":" Type [ "=" Expr ] NL
Choice    = "choice" IDENT [ Generics ] Body(Variant)
Variant   = IDENT [ "(" [ Params ] ")" ] NL
Distinct  = "distinct" IDENT "=" Type NL
```

`private` 不是关键字，只在字段名前面有特别的意思。这个字段只有声明它的模块能读、写、填（types.md 1.7）。

选择的各个分支用 `snake_case` 命名，例如 `not_found(path: String)`。区分类型的值写成 `UserId(7)`，取出里面的值写 `id.value`（types.md 1.2）。

### 5.6　函数、可撤销操作、工具

```
FnSig     = "fn" IDENT [ Generics ] "(" [ Params ] ")" [ "->" Type ] [ Uses ]
Fn        = "fn" [ Owner ] IDENT [ Generics ] "(" [ Params ] ")" [ "->" Type ] [ Uses ] Block NL
Owner     = "(" [ "var" ] IDENT ":" Type ")"      // 接收者：这是一个方法
          | IDENT "."                            // 类型名：这是类型上的函数
ActSig    = "act" IDENT [ Generics ] "(" [ Params ] ")" [ "->" Type ] [ "commutes" ]
Act       = ActSig "{" NL
                "forward" Block NL
                "backward" [ "(" IDENT ")" ] Block NL
            "}" NL
Tool      = "tool" IDENT "(" [ Params ] ")" [ "->" Type ] [ Uses ] Block NL
Uses      = "uses" Effect { "," Effect }
Effect    = "pay" | "fire" | "reweave"
Params    = Param { "," Param } [ "," ]
Param     = IDENT ":" Type
Generics  = "[" GenParam { "," GenParam } "]"
GenParam  = IDENT [ ":" Bound { "+" Bound } ]
Bound     = "Eq" | "Order" | "Hash" | "Json"
```

- `act` 的签名不用写 `uses`：可撤销是 `act` 本身的含义。
- `backward(x)` 里的 `x` 是 `forward` 的返回值。`forward` 没有返回值时，`backward` 不带括号。
- 泛型约束只能是 `Eq`、`Order`、`Hash`、`Json` 四者之一，写其他名字报 `X0120`。
- `draft` / `apply` 只能直接写在工具体里（6.4），写在别处报 `X0403`。

**方法与类型上的函数。** X 没有类。要写成 `值.函数()` 的形式，就在 `fn` 后面写上所属的类型：

```x
/// 到另一个点的距离。
pub fn (p: Point) dist(to: Point) -> F64 {
    const dx = p.x - to.x
    const dy = p.y - to.y
    return sqrt((dx * dx) + (dy * dy))
}

/// 平移。
/// dx: 横向移动多少
/// dy: 纵向移动多少
pub fn (var p: Point) shift(dx: F64, dy: F64) {
    set p.x = p.x + dx
    set p.y = p.y + dy
}

/// 原点。
pub fn Point.origin() -> Point {
    return Point { x: 0.0, y: 0.0 }
}
```

- `(p: Point)` 是**接收者**，调用时写 `a.dist(to: b)`。接收者不算参数，所以这里只有一个参数，名字可写可不写（6.5）。
- `(var p: Point)` 表示方法会修改接收者。这样的方法只能对 `var` 变量或线的 `var` 字段调用，对 `const` 的值调用报 `X0711`。
- `fn Point.origin()` 是**类型上的函数**，不需要现成的值，调用时写 `Point.origin()`。构造函数都用这种写法。
- 方法和类型上的函数**只能写在文件顶层**。写在线或接口里报 `X0025`：线里的 `fn` 本来就属于这根线，接口只写签名。
- 只能给本模块（同一个目录）定义的类型加方法，否则报 `X0140`。方法名不能和字段名相同，否则报 `X0141`。
- 泛型类型的方法直接沿用类型的参数，例如 `fn (s: Stack[T]) top() -> Option[T]`。
- 文档里可以用 `接收者名: 说明` 说明接收者，和参数的写法一样（第 7 节）。

### 5.7　膜

```
Membrane  = "membrane" IDENT Version "{" NL
                "from" "shared" STR NL
                { { DOC NL } MemField }
            "}" NL
MemField  = "field" IDENT ":" Type "at" INT Access NL
Access    = "read" | "write" [ "layered" ]
```

共享内存的名字不能是空的（报 `X0020`）。字段能用的类型、偏移的规则、读写的含义见 [types.md](types.md) 9.3。

### 5.8　常量

```
ConstDecl = "const" IDENT [ ":" Type ] "=" Expr [ ElseClause ] NL
ElseClause = "else" [ "|" IDENT "|" ] Block
```

`ElseClause` 只用在函数体里（6.2）；顶层和线里的 `const` 不能带 `else`。

不写类型时，常量的类型就是值的类型；推断不出时要写出来（`X0323`）。值里可以用到别的常量，先后不限，但不能绕一圈又用到自己（`X0327`），代进去以后也不能太长（`X0329`，[types.md](types.md) 1.6）。

### 5.9　依赖的写法汇总

| 写法 | 含义 |
|---|---|
| `need canvas: Canvas@1` | 依赖：有第 1 版 Canvas 时织入 |
| `need audit: Audit@1 optional` | 可选依赖 |
| `need formats: Format@1 many` | 提供这个接口的几根线，用 `for` 挨个调用（[types.md](types.md) 9.6） |
| `give relight: Brightener@1` | 声明这根线提供什么；真正交出实现要用 `provide`（6.4） |
| `give format: Format@1 many` | 是几根里的一根，只给写了 `many` 的依赖用，不占键名 |

### 5.10　类型

```
Type       = TypeTerm { "|" TypeTerm }
TypeTerm   = [ "view" ] TypePath [ "[" Type { "," Type } "]" ] [ Version ] [ Refinement ]
TypePath   = { IDENT "." } IDENT          // 最后一段必须是 UpperCamel
Refinement = "in" Bound2 | "len" Bound2
Bound2     = Lit RangeOp Lit
RangeOp    = ".." | "..="
Lit        = [ "-" ] ( INT | FLOAT )
```

例如 `U8 in 1..=128`、`String len 1..=200`、`Result[Config, ReadErr | ParseErr]`、`view Snapshot[Gray8]`。

限制写错了（一个值也不满足、写在不能限制的类型后面）报 `X0328`（[types.md](types.md) 1.3）。

`|` 把几个类型并列，目前只用来写 `Result` 的错误部分。

### 5.11　测试

```
Test = "test" STR Block NL
```

```x
// shapes/area_test.x
test "圆的面积" {
    const a = area(Shape.circle(radius: 2.0))
    expect a > 12.56 and a < 12.57
}
```

- `test` 只能写在测试文件（文件名以 `_test.x` 结尾，2.1）的顶层。写在普通文件里，或者写在线里，报 `X0026`。
- 说明是一个不含插值的非空字符串，可以用中文。`test` 前面不能加 `pub`。
- 测试体里用 `expect` 检查条件（6.2），用 `weave 线名` 织入线、得到句柄，后面可以写 `as 键名` 给它的 `give` 换个名字（[testing.md](testing.md) 3.1）。`weave 线名` 只能写在 `test` 块里，写在别处报 `X0030`。
- 测试文件里也可以写记录、函数等普通声明，供测试使用。

---

## 6　语句与表达式

### 6.1　块

```
Block = "{" NL { Stmt } "}"
```

块里的每个语句都以 `NL` 结束。

### 6.2　语句一览

```
Stmt = ConstDecl
     | "const" TypePath "{" … "}" "=" Expr NL
     | "resource" IDENT "=" ( Expr [ ElseClause ] | Fire ) NL
     | "var" IDENT [ ":" Type ] "=" Expr NL
     | "set" Place "=" Expr NL
     | Place "<~" Expr NL
     | If NL | For NL | While NL | Trial NL | Hold NL | During NL | Reweave NL
     | "return" [ Expr ] NL
     | "break" [ IDENT ] NL | "continue" [ IDENT ] NL
     | "require" Expr NL
     | "expect" Expr NL
     | "wait" Expr NL                            // 等一段时间；等字段变化见 6.5
     | "provide" IDENT "=" Expr NL
     | Fire NL
     | "const" IDENT "=" Fire NL
     | Draft NL | Apply NL
     | Expr [ "undo" Expr ] NL

Place = IDENT { "." IDENT | "[" Expr "]" } | "self" { "." IDENT | "[" Expr "]" }
```

- 写成 `名字 = 值` 而没有 `set`，报 `X0102`，诊断会附带改正后的写法。
- `undo` 只能跟在以 `do` 开头的表达式后面（报 `X0402`）。
- `const 名字 = fire ...` 取 `fire` 的结果（`?` 以后的），用法同普通的 `const`。`fire` 不是表达式，除了 `together` 的一项（6.7），不能写在别的地方；带 `after quiet` 的 `fire` 不能取结果（报 `X0031`）。
- `resource 名字 = ...` 声明调用内的资源引用。只在一条语句开头依次出现 `resource`、标识符和 `=` 时识别，类型由来源推断。接受标准网络依赖与显式声明的本地资源接口的打开操作，见 [types.md 第 7.3 节](types.md)。
- `require` 只能写在 `trial` 块里（报 `X0404`）。
- `expect` 只能写在 `test` 块里（包括其中的 `if`、`for` 等块），写在别处报 `X0027`。条件不成立，这个测试就失败并停止。
- `<~` 的左边必须是一个位置（变量、字段或下标），否则报 `X0405`。
- `const 类型 { 字段, … } = 值` 把记录拆开，里面的写法和模式相同（6.6），但只能用名字、`_` 和再一层记录，否则报 `X0310`。

### 6.3　控制流

```
If     = "if" Cond Block { "else" "if" Cond Block } [ "else" Block ]
For      = [ Label ] "for" LoopName [ "," LoopName ] "in" Expr [ "step" Expr ] Block
While    = [ Label ] "while" Cond Block
Label    = IDENT ":"
LoopName = IDENT | "_"
Cond   = Expr | "const" IDENT "=" Expr
Trial  = "trial" Block [ "otherwise" Block ]
Hold   = "hold" Block
During = "during" IDENT Block
```

`break`、`continue` 后面可以写标签，表示跳出或继续那一层循环。标签只能用在它那个循环里面。`step` 不是关键字，只在 `for` 的这个位置有特别的意思。

`if const 名字 = 值` 取出 `Option` 里的值：是 `some` 就执行这一块，名字只在这一块里看得见。`while const` 每一圈重新求值，是 `none` 就结束。规则见 types.md 6.5。

`during` 可以嵌套。它只能写成线的成员，或者直接写在织入体、另一个 `during` 体里，不能放进 `if`、循环、`trial`、函数等里面；同一条依赖路径只能有一个 `during`，路径里同一个键也不能出现两次。违反时报 `X0452`。写在织入体、`during` 体里的 `during` 可以使用外层在它前面定义的局部名字，看到的是外层执行到它时的值；外层的体执行完以后它才开始，外层这一次没执行到它（例如提前 `return`），它就不生效。

`hold` 块执行期间，这根线在等待时也不让别的调用进来（[concurrency.md](concurrency.md) 第 5 节）。`hold` 只能写在线里（线的函数、工具、`act`、织入体、`during` 体），写在文件顶层的函数、测试等地方报 `X0029`。可以嵌套。

**`trial` 是"试一试"。** 块里的 `require` 都成立、执行到末尾，就算做成。没做成时，按相反的顺序撤回块里做过的 `do`，块里改过的线的字段（`var`、`keep`，包括经由线的 `fn`、`act` 改的）恢复成进入时的值，然后执行 `otherwise`。局部名字不恢复；只有撤销的代码（`backward`、`undo`、补偿）才改的字段，留着它改成的样子，例如记下“撤销过几次”。提前离开时：

| 怎样离开 | 结果 |
|---|---|
| `require` 不成立 | 没做成：撤回，执行 `otherwise` |
| `?` 遇到错误或 `none` | 没做成：撤回，把错误交给外面，不执行 `otherwise`；外面还有 `trial` 时也一样撤回 |
| `return`、`break`、`continue` | 算做成：做过的都留下 |

### 6.4　效应相关的语句

```
Fire    = "fire" Expr "compensate" ( "none" | Expr ) [ "after" "quiet" ]
Replace = "reweave" "{" NL ( Self | Dep { Dep } ) "}"                    // 表达式（6.5 的 Primary）
Self    = "replace" "self" "with" Expr NL
Dep     = "replace" IDENT "with" Expr NL
Plug    = "reweave" "{" NL ( "insert" | "retire" ) Expr NL { ( "insert" | "retire" ) Expr NL } "}"   // 表达式（6.5 的 Primary）
Draft   = "draft" Block
Apply   = "apply" "(" IDENT ")" Block
```

- `fire` 必须写 `compensate`；确实没有补救办法，就写 `compensate none`。漏写报 `X0410`。
- `compensate` 和 `after` 通常另起一行写（续接行，见第 3 节）。
- `compensate` 后面的表达式里，`it` 指 `fire` 的那个动作的结果（modules.md 4.4）。
- `reweave { replace self with 路径 }` 把这根线换成新版本。它是表达式，值是 `Result[Unit, upgrade.Refused]`，后面可以写 `?`，也可以交给 `const` 或 `match`（含义和能写在哪里见 [types.md](types.md) 8.6）。`replace self` 要单独写一个块。
- `reweave { replace 键 with 路径 }` 把提供这个依赖的线换成新版本，可以写几行，要么都换，要么都不换。它也是表达式，类型相同，但会等到换完才有结果（[types.md](types.md) 8.7）。
- `reweave { insert 路径 }` 插入一根新的线，`reweave { retire 全名 }` 拆出一根自己插入的线。可以写几行，两种可以混着写，要么都做成，要么都不做。它也是表达式，类型相同，也要等到做完（[types.md](types.md) 8.8）。
- `replace` 后面写本线某个 `need` 的键，指提供它的那根线，写错报 `X0170`。`insert`、`retire` 后面是 `String`，写成别的类型报 `X0320`。
- `replace self` 和别的操作写在一块里，`replace 键` 和 `insert`、`retire` 写在一块里，或者同一个键写了两次，报 `X0032`。空的 `reweave` 块报 `X0020`。
- 一个工具里最多有一个 `draft` 和一个 `apply`。只有 `apply` 没有 `draft`，或者重复出现，都报 `X0406`。

### 6.5　表达式与运算

从结合最松到结合最紧：

| 层级 | 运算 | 规则 |
|---|---|---|
| 1 | `and`、`or` | 左结合。**同一串里只能用其中一种**：`a and b or c` 报 `X0301`，必须写成 `(a and b) or c` |
| 2 | 比较 `==` `!=` `<` `<=` `>` `>=`，范围 `..` `..=` | **不能连写**：`a < b < c` 报 `X0302` |
| 3 | 加法类 `+` `-`、乘法类 `*` `/` `%`，位运算 `&`、`\|`、`^`、移位类 `<<` `>>` | 左结合。**同一串里只能用其中一类**：`a + b * c` 报 `X0301`，必须写成 `a + (b * c)`；`a - b + c` 可以。位运算里 `&`、`\|`、`^` 各是一类，`<<` 和 `>>` 合起来是一类：`a << 1 >> 1` 可以，`a & b \| c` 报 `X0301`，要写 `(a & b) \| c` |
| 4 | 前缀 `-`、`~`、`not`、`do`、`pay` | `not` 只作用于紧跟的一项，`not a == b` 报 `X0301`，要写 `not (a == b)` |
| 5 | 后缀 `.名字`、`(参数)`、`[下标]`、`?`、`? STR` | — |

```
Expr     = Logic
Logic    = Cmp { ( "and" | "or" ) Cmp }
Cmp      = Arith [ ( CmpOp | RangeOp ) Arith ]
CmpOp    = "==" | "!=" | "<" | "<=" | ">" | ">="
Arith    = Unary { ArithOp Unary }
ArithOp  = "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"
Unary    = "-" Unary | "~" Unary | "not" Unary
         | "do" Postfix
         | "pay" Postfix "within" Expr { "," Expr }
         | "wait" Arith "!=" Arith [ "within" Arith ]
         | Postfix
Postfix  = Primary { "." IDENT | "(" [ Args ] ")" | "[" Expr { "," Expr } "]" | "?" [ STR ] }
Args     = Arg { "," Arg } [ "," ]
Arg      = [ IDENT ":" ] Expr
Primary  = INT | FLOAT | QTY | STR | CHAR | MSTR | "true" | "false" | "self"
         | IDENT
         | "(" ")"                               // Unit 的值，例如 ok(())
         | "(" Expr ")"
         | "[" [ Expr { "," Expr } [ "," ] ] "]"
         | RecordLit
         | Lambda
         | Match
         | IfValue
         | Together
         | Replace
         | "weave" TypePath [ "as" IDENT ]
RecordLit = TypePath "{" [ FieldInit { "," FieldInit } ] [ [ "," ] ".." Expr ] [ "," ] "}"
FieldInit = IDENT ":" Expr
Lambda   = "|" [ IDENT { "," IDENT } ] "|" Expr
IfValue  = "if" Cond "{" Expr "}" { "else" "if" Cond "{" Expr "}" } "else" "{" Expr "}"
Match    = "match" Expr "{" NL { Arm NL } "}"
Arm      = Pattern [ "if" Expr ] "=>" ( Block | Expr )
```

- **`if` 当表达式**：每个大括号里正好一个表达式，可以换行，一定要有 `else`（否则报 `X0035`）。一条语句开头的 `if` 总是语句。

规则：

- **调用写参数名：** 参数有两个及以上时，每个参数都必须写名字，否则报 `X0201`。只有一个参数时可以写，也可以不写。调用方法时，`.` 前面的接收者不算参数。
- **`pay` 必须带 `within`**，漏写报 `X0420`。预算之间用逗号隔开；逗号后面是 `名字:`、关括号或换行时，预算到此为止，这个逗号属于外面的参数表、列表或记录，例如 `f(a: pay g() within 1s, b: 2)`。
- **`wait 膜.字段 != 旧值`** 等膜的字段变化，值是新读到的（types.md 9.3）。单独写一行也可以。`wait 100ms` 没有结果，只能单独写一行，用在表达式里报 `X0033`。
- **`名字[...]` 的含义由语义分析决定：** 方括号既可能是列表或映射的下标（`items[0]`、`ages["ann"]`），也可能是类型参数（`narrow[U8](x)`）。
- 末尾的 `..旧的`：没写出来的字段和 `旧的` 一样。
- **记录字面量与块的区分：** 一个路径的最后一段是 `UpperCamel`，并且紧跟 `{`，就是记录字面量（`CounterState { value: 0 }`）。由于值的名字必须是 `snake_case`，`if ready {` 里的 `{` 不会被误认为记录字面量。记录字面量的大括号里可以换行。
- **lambda** 的主体只能是一个表达式。
- **嵌套和长度有上限**：括号、语句块、类型、模式一共最多套 256 层，`a + b + ...`、`x.f().g()...`、`else if` 连着写最多 10000 项，超过了报 `X0034`。手写的代码碰不到，这条是给生成的代码定的。

### 6.6　模式

```
Pattern  = PatItem { "|" PatItem }                // 几个里任意一个
PatItem  = "_" | STR | "true" | "false"
         | PatLit [ ( ".." | "..=" ) PatLit ]     // 一个值，或者一段
         | IDENT [ "(" Pattern { "," Pattern } ")" ]
         | TypePath "." IDENT [ "(" Pattern { "," Pattern } ")" ]
         | TypePath "{" [ PatField { "," PatField } [ "," ] ] "}"
         | "[" [ PatElem { "," PatElem } [ "," ] ] "]"
         | "(" Pattern ")"
PatLit   = [ "-" ] ( INT | FLOAT ) | CHAR
PatField = IDENT [ ":" Pattern ] | ".."           // ".." 只能写在最后
PatElem  = Pattern | ".." [ IDENT ]               // 一个列表里最多一个 ".."
```

- `Point { x, y: 0 }` 里只写 `x`，就是把这个字段绑定成同名的名字。大括号里可以换行。
- 一段的两头都要写，少一头报 `X0020`：开口的范围写成条件，`n if n >= 90`。
- 圆括号只用来分组，里面可以换行，并列的情况很多时用它折行。

单独一个名字，是选择的一个分支（例如 `empty`）还是一个新绑定（例如 `other`），由语义分析根据被匹配值的类型决定。`OverBudget`、`RangeErr` 总是指预置的错误（types.md 6.4）。

### 6.7　`together`：几件事同时进行

```
Together     = "together" "{" NL { TogetherItem NL } "}"
             | "together" "for" IDENT "in" Expr [ "limit" Expr ] "{" NL Branch NL "}"
TogetherItem = IDENT ":" Branch
Branch       = Expr | "fire" Expr "compensate" ( "none" | Expr )
```

```x
const r = together {
    a: pay model_a.ask(prompt: q) within 2000tok, 8s
    b: pay model_b.ask(prompt: q) within 2000tok, 8s
}
// r.a、r.b

const summaries = together for doc in docs limit 4 {
    pay model.summarize(text: doc) within 1000tok, 10s
}

const answers = together for q in questions limit 3 {
    fire model.ask(q)
        compensate none
}
```

- **第一种写法：** 每一项写成 `名字: 表达式`，各项同时开始，全部完成后，整个块的值是一个记录，按名字取各项的结果。名字用 `snake_case`，同一个块里不能重复（报 `X0431`）。块里至少要有一项。
- **第二种写法：** 对列表的每一项各做一次。块里只能写一个表达式。结果是一个列表，顺序和原列表一致。`limit N` 表示最多同时进行 N 项，不写就全部同时开始。
- 每一项都只能是一个表达式，或者一个 `fire ... compensate ...`；要做好几步，就写成一个函数再调用它。
- 一项写成 `fire` 时，它的值是那个动作的结果（写了 `?` 就是 `?` 以后的），`compensate` 的规则和单独写的 `fire` 一样（6.4）。它不能带 `after quiet`（静止时才执行，没有结果，报 `X0031`），也不能放进括号或别的表达式里。
- `together` 只能出现在语句块里（函数体、工具体、织入体等），不能写在顶层常量或线的字段初始值里（报 `X0028`）。
- 各项不能修改块外的变量（报 `X0430`，语义分析检查）。
- 运行时的含义（同时开始、出错时取消其他项、撤回已做的效应、各项读到的字段）见 [concurrency.md](concurrency.md) 第 7 节。

---

## 7　文档注释

- 紧挨在声明上方的连续 `DOC` 行，就是这个声明的文档。中间空出一行 `///` 表示分段。
- **必须写文档的声明：** `strand`、`interface`、`give`、`tool`、`membrane`，以及所有 `pub` 声明。缺少文档报 `X0901`。
- 形如 `参数名: 说明` 的文档行，是该参数的说明，会生成到工具说明里每个参数的描述中。参数名必须是这个声明真实存在的参数（方法的接收者也算），否则报 `X0902`。
- 文档注释后面必须紧跟一个声明。悬空的文档注释报 `X0903`。

---

## 8　包清单 `x.pack`

每个包的根目录下有一个 `x.pack` 文件：

```
Pack    = "pack" IDENT "@" SemVer NL { DOC NL } { ( Depend | Allow | Listen | Start ) NL }
Depend  = "depend" IDENT [ "@" VerReq ] "from" Source
Allow   = "allow" ( "net" | "key" ) STR [ "for" IDENT ]
Listen  = "listen" STR "to" IDENT "." IDENT
Start   = "start" IDENT "." IDENT
Source  = "git" STR [ ( "tag" | "rev" | "branch" ) STR ] | "path" STR
SemVer  = INT "." INT "." INT
VerReq  = INT [ "." INT [ "." INT ] ]
```

```
pack photo_tools @1.4.0
/// 一组图像处理线。

depend acme_canvas @2.1 from git "https://github.com/acme/canvas" tag "v2.1.0"
depend shapes from path "../shapes"
```

`allow net` 是网络权限，`listen` 把端口接到一根线上，含义见 [net.md](net.md) 第 3、4 节（N1）；`allow key` 是可以用哪个由宿主保管的 key，见 net.md 3.1（I2）。`start 线名.工具` 写明这个包是命令行程序，从哪个工具开始，最多写一行，见 [run.md](run.md) 第 3 节（F20）。

依赖目前只支持 git 和本地路径。git 依赖不写 `tag`、`branch`、`rev` 时用默认分支的最新提交。`x build` 解析依赖时在根包目录生成 `x.lock`，记录每个 git 依赖实际使用的提交号（[modules.md](modules.md) 1.4）。

`x.pack` 里可以写 `//` 注释，必须独占一行。包、模块和依赖的规则见 [modules.md](modules.md) 第 1 节。

---

## 9　前端检查汇总

下表列出由语法分析阶段（不需要类型信息）完成的检查：

| 检查 | 诊断码 |
|---|---|
| 非 ASCII 标识符、非法字符 | X0001 |
| 字符串、转义、数字、后缀、插值 | X0002–X0006 |
| `///` 没有独占一行 | X0007 |
| 制表符 | X0010 |
| 缩进与大括号不一致 | X0012 |
| 括号不配对 / 文件结束时括号未关 | X0013 / X0014 |
| 语法错误 / 分号 | X0020 / X0021 |
| `use` 的位置、`pub strand`、`else` 另起一行 | X0022 / X0023 / X0024 |
| 方法、`test`、`expect`、`together` 的位置 | X0025 / X0026 / X0027 / X0028 |
| `hold` 的位置 | X0029 |
| `together` 里名字重复 | X0431 |
| 嵌套太深、连着写得太长 | X0034 |
| 命名风格 | X0101 / X0103 |
| 修改变量没写 `set` | X0102 |
| 泛型约束 | X0120 |
| 调用没写参数名 | X0201 |
| 运算混用 / 比较连写 | X0301 / X0302 |
| `undo`、`draft` / `apply`、`require`、`<~` 的位置 | X0402–X0406 |
| 一根线有多个 `weave` | X0408 |
| `fire` 没写 `compensate` | X0410 |
| `pay` 没写 `within` | X0420 |
| 文档注释 | X0901–X0903 |
