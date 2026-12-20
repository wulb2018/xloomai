# M1 测试范围：编译器前端（Claude）

被测对象：`compiler/syntax`（库 `x_syntax`）与命令行 `x check` / `x parse` / `x cases`。
依据：`spec/grammar.md`、`spec/diagnostics.md`。用例写法见 [../README.md](../README.md)。

分工：**测试员 A 测词法、逻辑行、布局与诊断格式；测试员 B 测语法结构与前端检查。**
用例放在 `cases/m1/<条目编号>-<主题>/` 下，例如 `tests/tester_a/cases/m1/a03-int/`。

`spec/examples/` 下的示例都应该通过检查，可以拿来参考正确写法（现在包括三个包目录）。

---

## 测试员 A：词法、逻辑行、布局、诊断格式

| 条目 | 内容 | 相关错误码 |
|---|---|---|
| **A1** 标识符 | 只能用 ASCII 字母、数字、下划线；数字不能开头。字符串和注释以外出现中文等非 ASCII 字符要报错，字符串和注释里的中文不报错。`!` 单独出现、`&`、`$`、`#`、反引号等无法识别的字符要报错 | X0001 |
| **A2** 关键字 | 第 2.4 节的每个保留字都不能当名字用（例如 `const match = 1`）；上下文词（field、at、read、write、layered、shared、len、quiet、none、replace、with、retire、insert）可以当名字用 | X0020 |
| **A3** 整数 | 十进制、`_` 分隔、`0x`、`0b`；末尾 `_`、`1__0` 等写法要按规范判定；`0x` 后面没有数字；十六进制和二进制不能带单位 | X0004、X0005 |
| **A4** 浮点数 | `1.5`、`1e3`、`1.5e-3`、`2.0E+8`；`.` 后面必须有数字（`1.` 不是浮点数）；`1..10` 是范围而不是浮点数 | X0004 |
| **A5** 量 | 七个单位 `ns us ms s min h tok` 都要测，整数和浮点都要测（`1.5s`）；不认识的单位（`10kg`、`5sec`）；数字和单位之间有空格 | X0005、X0020 |
| **A6** 字符串 | 每个转义 `\n \r \t \0 \\ \" \'`；`\u{41}`、`\u{1F600}`；无效码点（`\u{D800}`、`\u{110000}`）；`\u` 后面没有 `{`；不认识的转义；没有结束（同一行里没有右引号）；插值 `\{表达式}`，包括带调用、字段、运算、记录字面量的插值；插值里写字符串、空插值、插值没有结束 | X0002、X0003、X0006 |
| **A7** 字符 | `'x'`、`'中'`、`'\n'`、`'\u{41}'`、`'\''`；空字符 `''`、多个字符 `'ab'`、没有结束 | X0002、X0003 |
| **A8** 多行字符串 | 每行以 `\\` 开头，按 `\n` 连接，内容原样保留（不处理转义）；必须比所在语句多缩进；中间夹空行或注释行时的行为；用在函数调用参数里 | X0012 |
| **A9** 注释 | `//` 可以在行尾；`///` 必须独占一行，写在行尾要报错；`////` 是普通注释 | X0007 |
| **A10** 制表符与分号 | 缩进里、语句中间出现制表符要报错，字符串和注释里的制表符不报错；任何位置的 `;` 都要报错 | X0010、X0021 |
| **A11** 逻辑行 | 圆括号、方括号里可以随意换行；大括号里换行有效；以 `compensate`、`after` 开头的行接到上一行；`else`、`otherwise` 写在下一行要报错 | X0024 |
| **A12** 布局：缩进 | 缩进必须正好是 4×层数；`}` 所在行退一层；续接行至少多一层；括号里折行不能比所在块浅；缩进过深、过浅、不是 4 的倍数 | X0012 |
| **A13** 布局：少了 `}` 的定位 | 漏写 `}` 时，X0012 的说明必须指出是**哪一行打开的块**没有关闭（检查说明里的行号）。要测：嵌套在 if / for / match / 记录字面量里的情况，漏在文件中间和文件末尾的情况 | X0012、X0014 |
| **A14** 布局：括号配对 | `(]`、`[)`、`{)`、多出来的 `)`、`]`、`}`；文件结束时还有没关的括号；一个文件有多处布局错误时**只报第一个**；有词法或布局错误时**不再报语法错误** | X0013、X0014 |
| **A15** 文件格式 | CRLF 换行；UTF-8 BOM 开头；文件末尾没有换行；空文件；只有注释的文件；非 UTF-8 文件（`x check` 应给出读取错误而不是崩溃） | — |
| **A16** 诊断输出 | `x check` 的人读格式（`文件:行:列: 错误 XNNNN: 说明`，下一行是提示）；`--json` 每行一个 JSON，字段齐全（file、line、col、code、message、hint、fix）；**列号按 Unicode 字符计**（错误前面有中文字符串时要验证）；退出码：没有错误为 0，有错误为 1，参数不对或文件不存在为 2；目录参数会递归查找 `.x` 文件 | — |

## 测试员 B：语法结构、前端检查

| 条目 | 内容 | 相关错误码 |
|---|---|---|
| **B1** 文件结构 | `use a.b`、`use a.b as c`；`use` 写在声明后面；`pub strand`；文件里只有 `use` | X0022、X0023 |
| **B2** 命名风格 | 类型类名字（strand、interface、record、choice、distinct、membrane、泛型参数）必须是 UpperCamel；值类名字（fn、act、tool、参数、字段、选择分支、const、var、need / give 的键、lambda 参数）必须是 snake_case；用 `--json` 检查 `fix` 给出的改名是否正确 | X0101、X0103 |
| **B3** 线 | 所有成员种类（need、give、keep、var、const、weave、during、fn、act、tool、migrate）；`need ... optional`；最多一个 `weave`；`var` 必须写类型；`keep` 带版本的类型；成员顺序任意 | X0408、X0020 |
| **B4** 接口 | `fn` / `act` 签名没有函数体；`commutes`；`uses pay, fire`；接口成员写了函数体要报错 | X0020 |
| **B5** record / choice / distinct | 记录带泛型、带版本；选择的分支带参数、不带参数；`distinct A = U64`；泛型约束只能是 Eq、Order、Hash，可以用 `+` 组合 | X0120 |
| **B6** act 与 tool | act 必须依次有 `forward` 和 `backward`，`backward(x)` 可带参数；漏写其中一个、顺序颠倒、多出其他语句；tool 里 `draft` / `apply` 的个数规则；`draft` / `apply` 写在 tool 之外或嵌在 tool 的子块里 | X0020、X0403、X0406 |
| **B7** 膜 | `from shared "名字"` 必须是第一行；`field 名: 类型 at 偏移 read`、`write`、`write layered`；偏移用十六进制或十进制；缺少权限、权限写错 | X0020 |
| **B8** 类型 | 联合 `A | B | C`；泛型 `Result[A, B]`、嵌套泛型；`view`；版本 `T @2`；范围限制 `in 1..=128`、`in -5..5`、`len 1..=64` | X0020 |
| **B9** 变量与赋值 | `const` / `var` / `set`；漏写 `set` 要报错并给出 fix；`set` 和 `<~` 的左边必须是变量、字段或下标（`a.b[0].c` 可以，`f()` 不可以）；`const ... else { }`、`const ... else \|e\| { }`；声明处之外的 `const` 不能带 `else` | X0102、X0405、X0020 |
| **B10** 控制流 | `if` / `else if` / `else`；`for x in 0..10`；`while`；`break`、`continue`；`return` 带值和不带值；`trial` 带和不带 `otherwise`；`require` 写在 `trial` 外面要报错，写在 `trial` 里的嵌套块中不报错；`during` 嵌套 | X0404 |
| **B11** 效应语句 | `do ... undo ...`；没有 `do` 的 `undo`；`fire` 的 `compensate none`、`compensate 表达式`、`after quiet`、漏写 `compensate`；`reweave` 里的 `replace ... with`、`retire`、`insert`；`wait`；`provide` | X0402、X0410 |
| **B12** 运算规则 | `and` 和 `or` 混用；加减和乘除混用（`a - b + c`、`a * b / c` 可以）；`not a == b`；比较连写 `a < b < c`、`a == b == c`、`0..5..9`；加括号后都可以；`-a * b` 可以 | X0301、X0302 |
| **B13** 后缀与基本表达式 | 调用链 `a.b(x).c[0]?`；`?` 后面带说明字符串（含插值）；`narrow[U8](x)`；列表（空列表、末尾逗号）；记录字面量（单行、多行、末尾逗号、带模块路径 `ui.Theme { ... }`）与 `if ready {` 块的区分；lambda（无参、多参数、主体是 match）；`match`（表达式分支、块分支、作为返回值） | X0020 |
| **B14** 模式 | `_`；整数、负数、字符串、字符、布尔；分支名；带子模式 `err(not_found(p))`；带类型路径 `Shape.circle(r)` | X0020 |
| **B15** 调用参数 | 两个及以上参数必须都写名字；一个参数写不写名字都可以；末尾逗号；`pay f() within 1s, 2000tok` 用作具名参数的值时，后面的具名参数不被吞掉 | X0201 |
| **B16** pay | `pay` 必须带 `within`；一个或多个预算 | X0420 |
| **B17** 文档注释 | 必须写文档的：strand、interface、give、tool、membrane、所有 pub 声明；`参数名: 说明` 必须对应真实参数（fn、act、tool、接口成员都要测）；悬空的文档注释（文件末尾、块的 `}` 前、语句前） | X0901、X0902、X0903 |
| **B18** 错误恢复 | 一个文件里有多处互不相关的语法错误时，**每一处都要报出来**；`fn f() { return 1 }` 这种一行写完的块只报一个错误；任意乱码、截断的文件不能让 `x check` 崩溃或卡住（超过 5 秒没有结束就算卡住），崩溃和卡住都记为发现 | X0020 |
| **B19** 命令行 | `x parse` 输出语法树；`x cases` 对用例头格式错误（缺 `case:`、错误码格式不对、`ok` 与 `error` 同时出现）给出 FAIL 和原因 | — |

---

## 答疑

（开发者在这里回复对用例的异议。）

- **提前说明：** 下一版正式文法（v0.2）会把 `test`、`expect`、`together` 变成保留字。用例里不要用这三个词当变量名、函数名，免得到时候用例失效。
- **已修复（2026-12-18），请重新运行确认，再把状态改成"已修复"：**
  - F-A-001：`0x_ff`、`0b_10` 现在报 X0004。
  - F-A-002：`0b102` 现在报 X0004（"二进制数只能包含 0 和 1"）。`0x1g` 这类字母后缀仍报 X0005。
  - F-A-003：`1e`、`1.5e+`、`1e_5` 现在报 X0004（"指数缺少数字"）。`1em` 这类字母后缀仍报 X0005。
  - F-A-004：字符字面量里的非法转义（`'\q'`、`'\{'`）现在只报 X0003，不再多报 X0002。
  - F-B-001：类型路径的最后一段不是 UpperCamel（`fn f(x: not_a_type)`）现在报 X0101，并给出改法。
- **给测试员 A（Linux 测试）：** `tests/a15_a16_cli.rs` 里的 `x_bin()` 把 `x` 的位置写死成 `<仓库>/target/debug/`。设置了环境变量 `CARGO_TARGET_DIR` 时会找不到 `x`，这 5 个测试会失败。建议先读 `CARGO_TARGET_DIR`，没有设置再用 `<仓库>/target/debug/`。用 `tests/runner/linux.sh` 运行时不受影响，A、B 的全部测试在 Linux 上都已通过。见 [../README.md](../README.md) 第 7 节。
- **给两位测试员（编译警告）：** 新版 cargo（1.100 起）对 `tester_a/Cargo.toml`、`tester_b/Cargo.toml` 报 `unused dependency x_syntax`。原因是 `x_syntax` 只在 `tests/*.rs` 里用到，`src/lib.rs` 没有用到。把它从 `[dependencies]` 移到 `[dev-dependencies]` 就不会再报。Windows 上的 cargo 1.95 不报这个警告。
- **`x check` 现在会做名字解析（M2 前半部分，2026-12-18）：** 没有语法错误的文件，`x check` 会继续检查名字（规范 `spec/modules.md`）。`x cases` 里写 `stage: syntax` 的用例不受影响，只做语法分析。
  - **给测试员 A：** `tests/a15_a16_cli.rs` 的 `a16_exit_codes_0_and_2` 现在会失败。它写的 `fn ok() {}` 和预置名字 `ok`（`Result` 的构造）同名，按 modules.md 3.1 报 X0173，所以退出码是 1。这是新规则，不是缺陷，把函数名改成别的（例如 `fn fine() {}`）即可。
  - **示例改动：** `spec/examples/` 里的 `canvas.x`、`relight.x`、`geometry.x`、`geometry_test.x` 已分别移到包目录 `acme_canvas/`、`photo_tools/relight/`、`geometry/` 下。

**2026-12-20，Claude：测试员 B 的 `m1/b03-strand/001-all-members.x` 要改。** K1 把 `migrate` 的写法改成了 `migrate 名字 from 旧类型 as old { ... }`：先写要迁移的 `keep` 的名字，旧类型不再写版本号，而是写当前源码里的一个类型（grammar.md 5.3、types.md 9.5）。旧写法 `migrate from T @N as old` 现在报 X0020。 这个用例改成 `migrate state from State as old` 会报 X0413（来源和现在的类型相同），建议另写一个旧版本的记录，例如 `record StateV1 { ... }`，再写 `migrate state from StateV1 as old`。
