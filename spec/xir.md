# X 语言规范 · XIR（中间表示）

版本：v0.2（2026-12-20 定稿，排期 W1；按 Codex 在需求单 009 回单里的评审修订）。v0.1 已由 Codex 确认（需求单 007）。v0.2 只做增量：v0.1 的写法全部有效，`xir 0.1` 的文件照旧按 v0.1 读；新增"可以等待的调用"（第 13 节），并修改了 7.1、7.2 里临时主人和线主人名下内存的生命周期。2026-12-20 增补 6.3：换线时 `keep` 的交接（排期 K1，只在 v0.2）。2026-12-21 增补 7.3 的 `host.now`、`host.mono`：时钟由宿主提供（只在 v0.2）；第 14 节测试单元（排期 T4，按需求单 022 的评审定稿）。增补 6.4：网络范围 `net` 和监听 `listen`（排期 N1，只在 v0.2）。2026-12-22 增补 5.1 的 `remote` 接口（排期 N2，只在 v0.2）；7.6 换掉自己的 `host.reweave`、`host.reweave_error`（排期 I2，需求单 028，只在 v0.2），6.3 写明换线时在途的调用怎么结束。

XIR 是编译器中端交给后端的中间表示：降级（M3，Claude）把类型检查过的 X 程序翻译成 XIR，代码生成（C1，Codex）把 XIR 翻译成机器码，链接（Codex）把机器码和描述符打包成 `.xs` 镜像。**本文是双方的契约**，Rust 里的定义在 `compiler/xir`（库 `x_xir`），两边都以它为准。

XIR 有两种写法：内存里的数据结构，以及一种文本格式（第 9 节）。文本格式能完整表示数据结构，打印后再读入，得到的数据结构不变。命令行 `x xir` 读入文本、校验并报告错误（第 10 节）。

---

## 1　原则

- **一个单元对应一个镜像。** 一根线的镜像需要的一切都在一个 XIR 单元里：线的头部、用到的接口和膜、类型表、只读数据、它调用到的全部函数（包括别的模块、别的包的函数，降级时复制进来）。
- **一切显式。** X 的类型已经擦除成机器类型，数据已经按第 3 节布局好，织入体已经展开成状态机，撤销已经写成登记操作。后端不需要懂 X 的语义。
- **和运行时打交道只通过宿主操作**（第 7 节）。宿主操作的名字、参数和含义在这里规定；它们怎样映射到 `HostApi` 的函数表，由运行时决定（ABI v5，见第 11 节）。
- **只有两种非局部出口**：`fail`（断线）和 `cancel`（放弃当前这次调用，回到最近的宿主边界）。其余控制流都是普通的跳转和返回。

---

## 2　机器类型

| 类型 | 含义 |
|---|---|
| `i8` `i16` `i32` `i64` | 整数。有无符号由指令区分（`udiv`、`icmp.ult` 等） |
| `f32` `f64` | IEEE 754 小数 |
| `ptr` | 地址，64 位 |

布尔值用 `i8` 表示，`0` 是假，`1` 是真。比较指令的结果都是 `i8`。

---

## 3　数据布局

X 的值在内存里怎么放。镜像之间按这里的布局传值（跨线调用的参数和返回值、工具的参数、膜的字段），所以**所有镜像必须一致**。

### 3.1　内置类型

| X 类型 | 大小 | 对齐 | 内容 |
|---|---|---|---|
| `Unit` | 0 | 1 | 无 |
| `Bool` | 1 | 1 | `0` / `1` |
| `I8` `U8` | 1 | 1 | |
| `I16` `U16` | 2 | 2 | |
| `I32` `U32` | 4 | 4 | |
| `I64` `U64` | 8 | 8 | |
| `F32` / `F64` | 4 / 8 | 4 / 8 | |
| `Char` | 4 | 4 | Unicode 码点 |
| `Duration` | 8 | 8 | `i64`，纳秒 |
| `Tokens` | 8 | 8 | `i64`，token 数 |
| `String`、`Bytes` | 16 | 8 | `{ data: ptr @0, len: i64 @8 }`，`len` 是字节数，`String` 是 UTF-8。内容不可变 |
| `List[T]` | 8 | 8 | 指向表头 `{ data: ptr @0, len: i64 @8, cap: i64 @16 }`，元素按 `T` 的布局紧密排列（相邻元素间隔为 `T` 的大小向上取整到 `T` 的对齐） |
| `Map[K, V]` | 8 | 8 | 指向运行时的映射表，内部结构由运行时决定；操作由支撑库提供（以后的版本规定） |
| `RangeErr`、`OverBudget` | 0 | 1 | 无（v0.1 不带数据） |
| `Preview[T]` | 同 `T` | 同 `T` | 草稿本身 |

**全零就是默认值：** 全零的 `String` / `Bytes` 是空串（`data` 可以是 null），全零的 `List` / `Map` 指针表示空列表、空映射。所以清零的帧和状态区里，这些字段都是合法的空值。

### 3.2　记录

`record` 按声明顺序排列字段：每个字段放在当前偏移向上取整到它的对齐处；整体的对齐是各字段对齐的最大值（没有字段时为 1）；整体大小是最后的偏移向上取整到整体的对齐。

`distinct` 的布局和它的底层类型相同。

### 3.3　带标签的值

`choice`、`Option`、`Result` 都是**带标签的值**：

- 偏移 0 处是 `i32` 标签，表示是第几个分支（从 0 开始）；
- 分支的数据当作一个记录（字段按分支声明的顺序），所有分支的数据从同一个偏移 `P` 开始，`P` = 4 向上取整到各分支数据对齐的最大值；
- 整体对齐 = max(4, 各分支数据的对齐)；整体大小 = (`P` + 各分支数据大小的最大值) 向上取整到整体对齐。

| 类型 | 分支顺序 |
|---|---|
| `choice` | 声明的顺序 |
| `Option[T]` | `none` = 0，`some(T)` = 1 |
| `Result[T, E]` | `ok(T)` = 0，`err(E)` = 1 |
| 错误的并集 `A \| B`（只出现在 `Result` 的错误部分） | 成员按规范文本（3.4）的字典序排列，标签是成员的序号，数据就是这个成员的值 |

全零的 `Option` 是 `none`，全零的 `Result` 是 `ok`（数据全零）。

### 3.4　规范类型文本

类型在 XIR 里写成**规范文本**，用于类型表、接口签名和接口指纹：

- 内置类型写原名：`I64`、`String`、`List[U8]`、`Map[String, I64]`；
- 自己定义的类型写**全名**：模块全名（modules.md 1.1；单文件模块的全名是文件名去掉 `.x`）加 `.` 加类型名，例如 `acme_canvas.Gray8`、`photo_tools.relight.Mode`；
- 模块全名里字母、数字、`_`、`.` 以外的字符，写成 `_`、这个字符码点的小写十六进制、`_`，例如单文件模块 `005-case` 写成 `005_2d_case`。模块全名的各段可以数字开头（`9digit.Point`），类型名不行。单元名（12.1）、线和接口、膜的名字（第 5、6 节）、函数名（12.2）里的模块全名也这样写，例如 `unit "005_2d_case.S"`。这种转写不是一一对应的（`a-b` 和 `a_2d_b` 都写成 `a_2d_b`）：一起编译的模块里有两个转写后相同时，降级报 `X1102`，一个单元也不生成；
- 泛型写出实际的类型参数：`acme_canvas.Snapshot[acme_canvas.Gray8]`；
- 逗号后面一个空格，`|` 两边各一个空格，没有别的空格；
- 错误的并集按成员的规范文本去重、排序：`Result[String, OverBudget | photo_tools.AskErr]`。

### 3.5　类型表

单元里出现的每个自己定义的类型（以及它的每种泛型实例），只要出现在接口、膜、工具的签名里，就要在类型表里写出布局（9.3）。校验时按本节的规则重新计算，大小、对齐、偏移必须一致。宿主靠类型表把工具的参数从模型的输入转换成 X 的值，并把返回值、草稿展示给模型。

---

## 4　单元的组成

| 部分 | 内容 |
|---|---|
| 版本行 | `xir 0.1` |
| 单元名 | `unit "线的全名"`，例如 `unit "photo_tools.relight.Relight"`；库单元写 `unit "模块的全名" library`（4.1） |
| 类型表 | `type` 声明（9.3） |
| 接口 | 用到的每个接口：自己 `give` 的和 `need` 的（第 5 节） |
| 膜 | 用到的每个膜（5.3） |
| 只读数据 | `data` 声明：字符串、字节串 |
| 外部函数 | `extern func`：由标准库的原生部分提供的函数 |
| 线的头部 | `strand`（第 6 节）。库单元没有 |
| 函数 | `func`（第 8 节） |

各部分的名字：函数和数据以 `@` 开头（`@photo_tools.relight.lift`），类型、接口、膜用带引号的规范文本。

### 4.1　线单元与库单元

- **线单元**（不写 `library`）对应一根线，链接成一个 `.xs` 镜像。它是**封闭的**：这根线直接或间接用到的每个 `local` 函数（同一个包里别的模块的函数、泛型函数的实例、降级生成的辅助函数）都复制在这个单元里，只有 `extern func` 由外面提供。所以函数和数据的名字只需要在单元内不重复，不同单元里同名的函数互不相干。
- **库单元**（写 `library`）没有线的头部，不能链接成镜像。降级为每个模块生成一个库单元，里面是这个模块的非泛型函数（第 12 节），用来尽早发现降级不支持的写法，也可以单独交给代码生成测试。库单元没有依赖键，所以：不能有 `entry` 函数，`step` 函数只能是 `step branch`、`step body`、`step local`（13.1，`xir 0.2`；其余的 `step` 函数只能由线的头部或接口结构引用，X1008）；不能用 `host.state`（X1009）；用到依赖键的宿主操作（`host.provide`、`host.call`、`host.act`、`host.field_read`、`host.field_write`）引用的键都不存在（X1003）。其余宿主操作（主人与内存、`host.log`、`host.undo`、`host.after_quiet`、`host.trial*`、`host.together`、`host.pay`、`host.sleep`、`host.hold*`）可以用：库单元里的函数被复制进线单元以后，在那根线的上下文里执行。

---

## 5　接口与膜

### 5.1　接口声明

```
iface "acme_canvas.Canvas" @1 {
    fn len() -> "I64"
    fn read() -> "acme_canvas.Snapshot[acme_canvas.Gray8]"
    act add_layer(name: "String") -> "acme_canvas.Layer" commutes
    fn write_if(rev: "acme_canvas.Rev", pixels: "acme_canvas.Gray8") -> "Result[acme_canvas.Rev, acme_canvas.Conflict]" uses fire
}
```

成员的顺序、参数的顺序与 X 源码里的接口声明相同。没有返回类型的成员写 `-> "Unit"`。

能跨机器的接口在版本号后面写 `remote`（v0.2，N2）：`iface "acme_search.Search" @1 remote { ... }`。它不影响 5.2 的结构和指纹；宿主按类型表编码参数和结果，规则见 [remote.md](remote.md)。违反时报 X1015，写在 `xir 0.1` 里报 X1013。

### 5.2　接口的 ABI 结构

提供方交给宿主的接口值是一个结构，字段依次是：

1. `this`：指向提供方的状态区（6.2）；
2. 每个 `fn` 成员一个字段，名字是成员名；
3. 每个 `act` 成员两个字段：成员名（forward）和 `成员名.backward`。

每个字段都是 8 字节，第 `i` 个字段的偏移是 `8 × i`。接口指纹（ABI 的 `FieldDesc`）里每个字段的类型文本是：

| 字段 | 类型文本 |
|---|---|
| `this` | `ptr` |
| `fn` 成员 | `fn(名字: 类型, ...) -> 返回类型`，有效应时后面加 ` uses pay`、` uses fire` 或 ` uses pay, fire` |
| `act` 成员 | `act(名字: 类型, ...) -> 返回类型`，可交换时后面加 ` commutes` |
| `成员名.backward` | `backward(名字: 类型, ..., result: 返回类型)`；返回类型是 `Unit` 时不写 `result` |

接口描述的名义名是接口的全名（例如 `acme_canvas.Canvas`），主版本是 `@` 后面的数。`x_xir` 提供 `Iface::abi_fields()`，直接给出这张字段表。

每个函数字段指向一个 `entry` 函数（8.2）。consumer 不直接调用这些函数，而是用 `host.call` / `host.act`（第 7 节）经提供方的调用队列调用。

**参数记录：** 调用成员时，参数按成员的参数顺序组成一个记录（3.2 的规则），调用方把它放在内存里，传它的地址；返回值放在调用方准备的返回槽里，布局就是返回类型的布局。`backward` 的参数记录就是 forward 当时的参数记录，结果是 forward 当时的返回槽。

### 5.3　膜

```
membrane "perf_tuner.RenderEngine" @1 {
    from shared "Local\\x_portal_engine"
    field fps: "F32" at 0x08 read
    field mode: "U8" at 0x04 write
    field volume: "F32" at 0x20 write layered
}
```

与 X 源码的膜声明一一对应。膜的字段只能用 `host.field_read` / `host.field_write` 读写。

校验时检查（types.md 9.3，不符合报 `X1010`）：字段的类型只能是 `Bool`、整数、`F32`、`F64`，底层是它们的 `distinct`，以及字段都是这些类型的 `record`；偏移是类型对齐的整数倍；字段占的字节互不重叠。

---

## 6　线的头部

```
strand "photo_tools.relight.Relight" @2 {
    state size 1 align 1
    need canvas "acme_canvas.Canvas" @1
    need audit "photo_tools.Audit" @1 optional
    need metrics "photo_tools.Metrics" @1 optional
    give relight "photo_tools.Brightener" @1
    weave @photo_tools.relight.Relight.weave frame 4 align 4
    during audit @photo_tools.relight.Relight.during_audit frame 4 align 4
    during audit metrics @photo_tools.relight.Relight.during_audit_metrics frame 4 align 4
    tool brighten(by: "U8") -> "Preview[acme_canvas.Snapshot[acme_canvas.Gray8]]" draft @photo_tools.relight.Relight.brighten_draft apply @photo_tools.relight.Relight.brighten_apply
    act canvas.add_layer
    act metrics.track
}
```

| 行 | 含义 |
|---|---|
| `state size S align A` | 状态区的大小和对齐（6.2） |
| `need 键 "接口" @主版本 [optional]` | 依赖。`键` 是源码里的名字，**不带** `?`；可选依赖在镜像里怎么表示由链接决定 |
| `need 键 membrane "膜" @主版本` | 膜依赖 |
| `give 键 "接口" @主版本` | 提供 |
| `weave @函数 frame S align A` | 织入体的状态机（8.3）和它的帧 |
| `during 键 ... @函数 frame S align A` | 条件块：依赖键的路径从外到内列出。嵌套的 `during` 各自一行，内层的路径以外层的路径开头，外层写在前面。**宿主先把外层的体执行完，再进入内层**（降级靠这一点传递外层的局部名字，12.4） |
| `tool 名字(参数: "类型", ...) -> "类型" entry @函数` | 普通工具 |
| `tool 名字(...) -> "Preview[T]" draft @函数 apply @函数` | 先出草稿、凭许可提交的工具 |
| `act 键.成员` | 本线会调用的 `act`（织入前的占用检查用）。`commutes` 从接口声明里取 |
| `net "模式"` | 这根线得到的网络范围（6.4，v0.2）。没有 `net` 行就不能联网 |
| `listen "地址" 键` | 把端口接到这根线 `give` 的 `std.net.Handler` @1 上（6.4，v0.2） |
| `write 键.字段` | 本线会用 `<~` 写的膜字段（同上）。`layered` 从膜声明里取 |

规则：

- 线的名字与单元名相同；
- 必须有且只有一个 `weave`；`need`、`give` 的键（合在一起）不能重复；`need`、`give` 写的主版本与单元里的接口、膜声明相同；`during` 路径里的每个键都必须是 `need`，路径不能重复；
- 工具返回 `Preview[T]` 时写 `draft @函数 apply @函数`，否则写 `entry @函数`；
- `act` 引用的必须是 `need` 的接口里的 `act` 成员；`write` 引用的必须是膜依赖里 `write` 的字段；
- 帧和状态区的对齐是 1 到 4096 之间的 2 的幂，大小是对齐的整数倍；`weave`、`during` 的帧至少 4 字节（8.3）；
- `weave`、`during` 引用 `step` 函数，`tool` 引用 `entry` 函数。

### 6.1　依赖的编号

宿主操作用 `键.成员`、`键.字段` 引用依赖。文本里写名字，数据结构里存序号：`need` 按出现的顺序从 0 编号，成员、字段按接口、膜里的顺序从 0 编号。

### 6.2　状态区

线的 `var`、`keep` 放在状态区里，布局由降级决定。状态区在第一次织入步骤之前由宿主分配并清零，拆出时释放。`host.state` 取得它的地址；`entry` 函数的 `this` 参数也是它。

`keep` 在换线时的交接见 6.3。

### 6.3　`keep` 的交接（v0.2）

`keep` 在换线时交给新版本（语言层的规则见 types.md 9.5）。线的头部为每个 `keep`、每个 `migrate` 各写一行：

```
keep state "counter.State" at 0 flag 40 shape "{value: I64, names: List[String], hits: I64}" out @counter.Counter.keep_out.state in @counter.Counter.keep_in.state
keep level "U8" at 24 flag 41 shape "U8" out @counter.Counter.keep_out.level in @counter.Counter.keep_in.level
migrate state shape "{value: I64, names: List[String]}" @counter.Counter.migrate.state.3.entry
```

| 部分 | 含义 |
|---|---|
| `keep 名字 "类型"` | 源码里的名字、规范类型文本（3.4）。这个类型和 `migrate` 的来源类型都写进类型表（3.5） |
| `at 偏移` | 值在状态区里的偏移 |
| `flag 偏移` | 状态区里一个字节的标志：0 表示这个 `keep` 还没有值 |
| `shape "结构"` | 结构文本，见下 |
| `out @函数` | 把值复制出去：`this` 是状态区，`ret` 指向宿主准备的空间（按这个类型的布局）。堆上的部分分配在这次调用的主人名下，宿主拿它当快照 |
| `in @函数` | 把值复制进来：`args` 指向一个结构相同的值。先检查 `keep` 写的限制，不满足时 `host.report` 写明原因后 `cancel`；然后深复制进状态区（归线的主人），标志设为 1 |
| `migrate 名字 shape "旧结构" @函数` | `args` 指向旧结构的值。执行 `migrate`，检查结果的限制，存进状态区（归线的主人），标志设为 1。`migrate` 里 `fail`、限制不满足时 `cancel` |

三种函数都是 `entry` 函数（8.1），返回 0；它们不等待，也不登记效应。

**结构文本**：用来判断新旧两个版本的值能不能原样交接。

- 内置类型写规范文本：`I64`、`String`、`Duration` 等；
- `List[S]`、`Map[K, V]`、`Option[S]`、`Result[S, E]`：里面写元素的结构文本；
- 记录（包括泛型记录的实例）：`{名字: S, 名字: S}`，按字段的顺序；
- 选择：`<名字 | 名字 {字段: S}>`，按分支的顺序，没有数据的分支只写名字；
- 错误的并集：`(S | S)`，按成员规范文本的顺序（3.3，也就是标签的顺序）；
- 区分类型：写它底层类型的结构文本；
- 递归：外层已经出现过的类型写成 `^n`，`n` 是往外数第几层；
- 类型自己的名字不出现在结构文本里。同一个 XIR 版本下，两个类型的结构文本相同，布局就相同。

**激活时。** 织入体开始时，`var` 照常求初始值；`keep` 只在标志为 0 时求初始值，求完把标志设为 1。所以依赖离开再回来（重新激活）时 `keep` 保留；宿主在织入体执行之前放进来的值，织入体也不会覆盖。

**换线时宿主的步骤**（`Replace`、`ReplaceWith`，以及 7.6 的 `host.reweave`）：

1. **预检。** 新版本的每个 `keep` 按名字找旧版本的 `keep`：没有，就照常初始化；结构文本相同，就交接；不同，就在新版本里找这个名字的、结构文本等于旧版本结构文本的 `migrate`；找不到就拒绝这次换线，旧配置不动。旧版本有、新版本没有的 `keep` 丢弃。旧镜像没有 keep 表（ABI v5 镜像、`xir 0.1` 的单元）时当作没有 `keep`。
2. **停下旧版本。** 照常停止接收调用，让在途的调用结束，再撤销旧版本的效应。在途的调用这样结束：
   - HTTP 请求和远程调用先做完；
   - 其余停在等待点的调用（第 13 节）收到取消，撤回自己的效应后结束；没停在等待点的，执行到下一个等待点或者结束。
3. **取快照。** 对要交接、要迁移的每个 `keep`：标志为 0 的（旧版本没有激活过）改为照常初始化；标志非 0 的，调用旧版本的 `out` 得到快照。快照在宿主名下，不指向旧镜像和旧状态区，所以旧版本可以释放、解除映射。
4. **放进新版本。** 新版本分配并清零状态区以后、执行织入体以前，按 keep 行的顺序调用 `in`（交接）或 `migrate` 的函数（迁移）。
5. **失败时退回。** 第 4 步 `cancel` 或断线，或者新版本织入失败：换线失败，退回旧版本。重新织入旧镜像，先用快照调用旧镜像的 `in`，再执行织入体；`var` 照常初始化。
6. **提交以后**释放快照。

规则：

- 只能写在 `xir 0.2` 的单元里（X1013）。`xir 0.1` 的单元没有 keep 表，`keep` 和 `var` 一样，每次激活都重新求初始值；
- `keep` 的名字不重复（X1011）；值和标志都在状态区里，值按类型对齐，标志不和值、也不和别的标志重叠（X1010）；
- `out`、`in`、`migrate` 引用的都是 `entry` 函数（X1008）；
- `migrate` 的名字必须是某个 `keep` 的；结构文本不能和这个 `keep` 现在的相同；同一个 `keep` 的 `migrate` 结构文本不重复（X1011）。

### 6.4　网络（v0.2，N1）

```
strand "weather.Weather" @1 {
    ...
    need http "std.net.Http" @1
    net "api.example.com:443"
    net "*.example.org"
}
```

- `net "模式"`：降级按 `x.pack` 的 `allow net` 算出这根线所在的包得到的范围，每个模式一行（[net.md](net.md) 第 3 节）。模式是 `*`、`主机`、`主机:端口`、`*.域名`、`*.域名:端口`，IPv6 地址写在方括号里；写错报 X1011。
- `need 键 "std.net.Http" @1` 是普通的依赖：织入的线里没有 `give` 它的，就由宿主自带的客户端提供，宿主按**调用方这根线**的 `net` 行放行（net.md 第 2 节）。
- `listen "地址" 键`：只出现在根包的线上。地址是 `主机:端口` 或 `:端口`；`键` 必须是这根线 `give` 的、接口是 `std.net.Handler` @1；同一个地址只能写一次。违反时报 X1011。宿主持有端口，每个请求变成一次对 `键.handle` 的调用（第 13 节的可以等待的调用）；`Replace` 时不关端口。
- 只能写在 `xir 0.2` 的单元里（X1013）。

---

## 7　宿主操作

宿主操作写成 `host.名字`。所有宿主操作都在**当前这次调用**的上下文里执行（隐含参数 `host`，见 8.1）。

### 7.1　状态与内存

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.state` | | `ptr` | 本线的状态区 |
| `host.owner_strand` | | `ptr` | 本线的主人：值活到拆出为止 |
| `host.owner_call` | | `ptr` | 当前这次激活的临时主人：激活结束时整体释放。`step` 函数的激活从第一步活到最后一步结束，中间停下多少次都不释放（v0.2，concurrency.md 8.1） |
| `host.owner_new` | | `ptr` | 新建一个临时主人，例如循环的每一轮 |
| `host.owner_free o` | `ptr` | | 释放 `host.owner_new` 建的主人和它的全部值 |
| `host.alloc o, size, align` | `ptr` `i64` `i64` | `ptr` | 在主人 `o` 名下分配，内容清零。不会返回 null：内存不够时这根线断线。可以从多个分支同时调用 |
| `host.free o, p` | `ptr` `ptr` | | 提前放弃主人 `o` 名下的一块（给线的字段换新值时放弃旧值）。`o` 是线的主人时，宿主等到当时已经开始的激活全部结束才回收（v0.2，concurrency.md 8.2）；`o` 是临时主人时可以立刻回收 |
| `host.log text, len` | `ptr` `i64` | | 写一条日志 |
| `host.report text, len` | `ptr` `i64` | | 给这次调用记下失败的原因，随后应当 `cancel`。用于工具的 `draft`、`apply` 里的 `?`（types.md 6.1）：宿主撤销这次调用的效应，把原因交给调用方 |

### 7.2　依赖、调用与效应

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.provide 键, v` | `ptr` | | `provide 键 = self`：`v` 指向按 5.2 填好的接口结构（放在 `host.owner_strand` 名下）。撤回由宿主自动登记 |
| `host.call 键.成员, args, ret` | `ptr` `ptr` | `i32` | 经提供方的调用队列调用 `fn` 成员。`0` 成功；非 `0` 表示这次调用被取消或提供方已经不在，调用方应当 `cancel` |
| `host.act 键.成员, args, ret` | `ptr` `ptr` | `i32` | 同上，调用 `act` 成员的 forward，成功后把对应的 backward 登记到调用方的撤销账本。`args`、`ret` 要一直有效到撤销或拆出为止（放在 `host.owner_strand` 名下） |
| `host.undo f, env` | `ptr` `ptr` | | 登记一个逆操作：撤销时宿主调用 `thunk` 函数 `f(env)`。用于 `do f() undo g()`、`fire` 的补偿、本线自己的 `act` |
| `host.after_quiet f, env` | `ptr` `ptr` | | `fire ... after quiet`：静止时宿主调用 `thunk` 函数 `f(env)`。动作执行时自己用 `host.undo` 登记补偿 |

**登记的内存要活多久。** 8.2 说"返回值的堆上部分只保证活到调用方取走"，登记进撤销账本的东西是例外：

- `host.act` 的 `args`、`ret`，**连同它们指向的全部内容**（字符串、列表等），要一直有效到对应的 backward 执行完，或者这根线拆出；
- `host.undo`、`host.after_quiet` 的 `env` 连同它指向的内容，要一直有效到 `f` 执行完，或者这根线拆出；
- `step` 函数的激活：v0.1 规定 `host.owner_call` 在每一步结束时释放；**v0.2 起改为活到整次激活结束**，存进帧里、跨越等待的值可以指向它名下的内存。

降级把前两项放在 `host.owner_strand` 名下（12.4）。

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.trial` | | `i64` | `trial` 开始：返回账本的位置 |
| `host.trial_ok m` | `i64` | | `trial` 成功：这段登记交给外层 |
| `host.trial_undo m` | `i64` | | `trial` 失败：按相反顺序撤销位置 `m` 以后的登记 |

`trial` 开始到 `trial_ok` / `trial_undo` 之间，这根线在等待时不交出执行权（concurrency.md 4.4）。

### 7.3　并行、预算与等待

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.together n, limit, f, env` | `i64` `i64` `ptr` `ptr` | `i64` | 运行 `n` 个分支：每个分支调用 `branch` 函数 `f(env, 序号)`，序号按源码顺序从 0 开始。`limit` 是最多同时运行的分支数，`0` 表示不限。结果：`-1` 全部正常结束；`k ≥ 0` 分支 `k` 最先用 `?` 传出了错误，其余分支已取消，整组的效应已撤销；`-2` 这次调用本身被取消 |
| `host.pay tokens, nanos, f, env` | `i64` `i64` `ptr` `ptr` | `i32` | `pay ... within`：在预算内调用 `thunk` 函数 `f(env)`。`tokens`、`nanos` 为 `-1` 表示不限。结果：`0` 完成；`1` 超出预算（这次调用登记的效应已撤销）；`2` 被取消 |
| `host.sleep nanos` | `i64` | `i32` | 阻塞地等待。`0` 等完；`1` 被取消 |
| `host.timer nanos` | `i64` | | 只能用在 `step` 函数里：`nanos` 纳秒后唤醒本次激活。随后 `step` 函数应当保存恢复点并返回 `PENDING` |
| `host.now` | | `i64` | 宿主的墙钟：从 1970-01-01 00:00:00 UTC 起的纳秒数，可能被调整、往回走（v0.2） |
| `host.mono` | | `i64` | 宿主的单调时钟：从某个固定起点起的纳秒数，不会变小（v0.2） |

`limit` 由降级保证不是负数：源码里写了 `limit` 而运行时的值不是正数时，降级生成的代码在调用 `host.together` 之前就 `fail`（types.md 8.4）。同样，`host.pay` 的 `tokens`、`nanos` 只会是 `-1`（源码里没写这一项）或者不小于 0 的数：`within` 写的预算算出来是负数时，降级生成的代码在调用 `host.pay` 之前就 `fail`，不会被当成"不限"。

**谁来扣 token。** `host.pay` 只设定预算，XIR 里没有扣费的操作。token 的实际用量由调用模型的原生代码（标准库的原生部分，或者经膜接入的模型适配器）收到用量时，通过当次调用的宿主上下文报告给宿主；宿主从这次调用所在的全部 `pay` 的预算里扣减（嵌套的 `pay` 一层层都扣），哪一层用完，哪一层的 `host.pay` 返回 `1`。时间预算由宿主按它的单调时钟计算。

`host.sleep`、`host.timer` 的 `nanos` 小于 0 时按 0 处理：`host.sleep` 立刻返回 `0`，`host.timer` 尽快唤醒。

**时钟由宿主提供。** 程序读时间只经过 `host.now`、`host.mono`（标准库的 `time.now`、`time.monotonic` 降级成它们，std.md 第 2 节）。`host.sleep`、`host.timer` 的时长，`host.pay` 的时间预算，以及宿主自己的计时（以后的草稿过期等），都按同一个宿主的单调时钟计算。所以换一个宿主，这些一起换：

- 正式运行的宿主读系统时钟；
- `x test` 的测试宿主给**虚拟时钟**：每个测试从固定的时间开始，只在这个测试的所有激活都在等定时器时才前进，并且直接跳到最早的那个唤醒时间；测试也可以自己拨钟（排期 T4）。

`host.now`、`host.mono` 不等待，不是取消点。`xir 0.1` 没有这两个操作（X1013）。

### 7.4　膜

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.field_read 键.字段, dst` | `ptr` | | 把字段的当前值复制到 `dst`（字段类型的布局） |
| `host.field_write 键.字段, src` | `ptr` | | `<~`：写入 `src` 处的值。旧值的复原、`layered` 的叠加由宿主处理 |

宿主对膜字段的保证（types.md 9.3）：

- **织入时**打开 `from shared` 的共享内存，检查每个字段的 `[偏移, 偏移 + 大小)` 都在这块内存里，不在时织入失败；
- **标量字段**（整数、小数、`Bool`，以及底层是它们的 `distinct`）的一次读、一次写都是完整的，不会撕裂（字段按自身大小对齐，宿主用对应宽度的原子读写）；记录字段按字节复制，不保证；
- **`Bool`**：读的时候，内存里不是 `0` 的字节都写成 `1` 交给线（包括记录里的 `Bool` 字段）；
- **复原**：`write` 字段拆出时，值还是这根线写的就写回原值，外部程序已经改过的保持现状并记一次漂移；`layered` 字段按层叠加，生效的是最上面一层。

### 7.5　取消点

**取消点**是会等待、并且可能报告"被取消"的宿主操作：`host.call`、`host.act`、`host.together`、`host.pay`、`host.sleep`。降级在每个取消点之后检查结果，被取消时以 `cancel` 结束（8.5）。取消发生在：`together` 的兄弟分支用 `?` 传出了错误；`pay` 超出预算；这根线正在拆出；被调用的提供方断线。

没有取消点的计算（纯计算的循环）不会被打断，到下一个取消点才停下（[concurrency.md](concurrency.md) 第 7 节第 8 条）。第 13 节的等待指令同样是取消点。

**撤销时的取消。** 宿主执行登记的逆操作（`host.undo` 的 `thunk`、本地 act 的 backward）时，里面的取消点也可能返回"被取消"（例如逆操作要调用的提供方已经不在）。这时降级生成的代码照常 `cancel`，**只结束这一项逆操作**；宿主记下它没有完成，继续按相反顺序执行其余的登记，不能因为一项被取消就停下，留下半份效应。手写的 XIR 也可以不检查结果、继续执行（例如 `spec/xir-examples/relight.xir` 的 `undo_note`）。

### 7.6　换掉自己（v0.2，排期 I2）

语言层见 [types.md](types.md) 8.6。

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.reweave path, len, why` | `ptr` `i64` `ptr` | `i32` | 请求把这根线换成 `path` 指的镜像：检查，通过就登记在这次调用上。`why` 指向一个清零的 `String`，结果是 `3`、`4` 时宿主写入原因，内容在 `host.owner_call` 名下 |
| `host.reweave_error why` | `ptr` | `i32` | 这根线最近一次换自己失败的原因。`0` 没有；`1` 有，写进 `why`，内存规则同上 |

`host.reweave` 的结果：

| 结果 | 含义 |
|---|---|
| `0` | 已登记 |
| `1` | 宿主没有放行；路径不在放行的目录里（绝对路径、`..`、经链接跳出）；或者这段代码不属于一根织入的线（测试单元） |
| `2` | 文件不存在，或者读不出来 |
| `3` | 不是可用的镜像，ABI 版本不支持，或者线的全名和自己不同 |
| `4` | 装配检查不通过，或者 `keep` 的预检不通过（6.3 第 1 步） |
| `5` | 这根线已经有一个请求在等 |

- **镜像在这时读进内存**，以后改动或删除文件不影响这次换线。
- **什么时候换。** 登记它的那次调用成功结束、结果交给调用方以后，先执行这根线已经登记、还没执行的 `after quiet` 动作，再从头走 6.3 的步骤（重新预检）。
- **作废。** 请求记在这次调用的账本里：调用 `cancel`、断线或者被取消，或者 `host.trial_undo`、`host.pay` 撤销了登记它的那一段，请求就作废，也不算失败。
- **失败的原因**在换线失败、重新织入旧版本**之前**记下，所以旧版本的织入体能读到。保留到下一次请求登记成功，或者这根线拆出为止。
- 两个操作都不等待，不是取消点，没有等待格的写法，在 `entry`、`step` 等各种函数里写法相同。`host.reweave_error` 在不属于织入的线的代码里返回 `0`。
- `xir 0.1` 没有这两个操作（X1013）。

---

## 8　函数

### 8.1　签名与隐含参数

```
func @photo_tools.relight.lift(i8, i8) -> (i8) {
...
}
```

- 参数和返回值都是机器类型。可以返回多个值，也可以不返回值：`-> ()`。
- **每个函数都有一个隐含的第一个参数 `host`**，指向当前这次调用的宿主上下文。XIR 里不写它；宿主操作使用它；调用别的函数时原样传下去。宿主调用 `entry`、`step`、`branch`、`thunk` 函数时把它作为第一个参数传入。
- `extern func` 只有签名，由标准库的原生部分提供，同样带隐含参数。

### 8.2　函数的种类

| 种类 | 签名（不含隐含参数） | 谁调用 | 返回值 |
|---|---|---|---|
| `local`（默认） | 任意 | 只被 XIR 代码调用 | 任意 |
| `entry` | `(this: ptr, args: ptr, ret: ptr) -> (i32)` | 宿主：接口的 `fn` / `act` / `backward`、工具、草稿、提交 | `0` 成功 |
| `step` | `(frame: ptr) -> (i32)` | 宿主：织入体、`during` 体的一步；v0.2 起按用途还有调用、分支、`pay` 的体和撤销、局部的可等待函数（13.1） | `0` DONE、`1` YIELD、`2` PENDING（分支另有 `3`，13.3） |
| `branch` | `(env: ptr, index: i64) -> (i32)` | `host.together` | `0` 正常结束，`1` 用 `?` 传出了错误 |
| `thunk` | `(env: ptr) -> (i32)` | `host.undo`、`host.after_quiet`、`host.pay` | `0` |

`entry` 函数的约定：

| 用途 | `args` | `ret` |
|---|---|---|
| 接口的 `fn` 成员、forward、工具 | 参数记录 | 返回槽 |
| `backward` | forward 的参数记录 | forward 的返回槽 |
| 草稿（`draft`） | 参数记录 | 草稿 `T` 的槽。草稿的内容放在 `host.owner_call` 名下，宿主把这次调用的临时主人（和参数记录）保留到提交或放弃 |
| 提交（`apply`） | 参数记录（与草稿的相同） | 草稿 `T` 的槽（只读，与 `backward` 的 `ret` 一样是输入） |

`draft`、`apply` 里的 `?` 遇到错误：用 `host.report` 记下原因，然后 `cancel`。

返回值的堆上部分（字符串的内容等）分配在 `host.owner_call` 名下；宿主在调用方取走之前不会释放它。

### 8.3　状态机：`step` 函数

织入体、`during` 体里会等待（`wait`），所以降级把它们展开成状态机（v0.2 起别的会等待的代码也可以，见第 13 节）：

- 帧由宿主在第一步之前分配并清零，大小和对齐写在线的头部；
- **帧的偏移 0 处是 `i32` 恢复点编号**，`0` 表示从头开始。`step` 函数开头按它跳到对应的位置；
- 要等待时，先 `host.timer`，把下一个恢复点编号和之后还要用的值存进帧，然后返回 `2`（PENDING）；主动让出时返回 `1`（YIELD）；做完返回 `0`（DONE）；
- 跨越等待的值只能放在帧或状态区里，`slot`（8.4）在函数返回时就失效了。

`step` 函数里的 `fail` 让这根线断线；`cancel` 放弃这次激活（宿主随后撤销它的效应）。

### 8.4　块与指令

函数体由若干**块**组成，第一个块是入口，**入口块不能作跳转目标**。每个块有参数（入口块的参数就是函数的参数），里面是一串指令，最后一条是终结指令（8.5）。值是 SSA 形式：每个值只定义一次，使用处必须被定义处支配。

写法：`v3 = iadd.s v1, v2`。下表中 `T` 表示操作数的类型，`.T` 表示要写出的类型后缀。

**常量与地址**

| 指令 | 结果 | 含义 |
|---|---|---|
| `iconst.T n` | `T` | 整数常量，`n` 按有符号或无符号能装进 `T` 即可 |
| `fconst.T x` | `T` | 小数常量，`x` 可以是 `inf`、`-inf`、`nan` |
| `null` | `ptr` | 空地址 |
| `data @名字` | `ptr` | 只读数据的地址 |
| `func @名字` | `ptr` | 函数的地址（填接口结构、交给 `host.undo` 等） |
| `slot size, align` | `ptr` | 本函数的栈上空间。每次执行到这条指令都把它清零，函数返回时失效。同一条 `slot` 在循环里每次执行可以得到同一块空间：上一次的内容不保留，降级也不依赖它 |

**整数**（两个操作数类型相同，结果同类型）

| 指令 | 含义 |
|---|---|
| `iadd` `isub` `imul` | 按补码回绕 |
| `iadd.s` `isub.s` `imul.s` | 有符号运算，溢出时断线 |
| `iadd.u` `isub.u` `imul.u` | 无符号运算，溢出时断线 |
| `sdiv` `srem` `udiv` `urem` | 除数为 0 时断线；`sdiv` 结果溢出（最小值除以 -1）时断线，`srem` 此时得 0 |
| `ineg.s` | 有符号取负，溢出时断线 |
| `band` `bor` `bxor`，`bnot` | 按位运算 |
| `ishl` `ushr` `sshr` | 移位，移位数按位宽取模 |

**指针**

| 指令 | 结果 | 含义 |
|---|---|---|
| `padd p, n` | `ptr` | `p` 加 `n`（`i64`）字节 |
| `pdiff p, q` | `i64` | `p - q` 的字节数 |

**比较**（结果都是 `i8`）

| 指令 | 含义 |
|---|---|
| `icmp.eq` `icmp.ne` | 整数或 `ptr` |
| `icmp.slt` `icmp.sle` `icmp.sgt` `icmp.sge` | 有符号 |
| `icmp.ult` `icmp.ule` `icmp.ugt` `icmp.uge` | 无符号 |
| `fcmp.eq` `fcmp.ne` `fcmp.lt` `fcmp.le` `fcmp.gt` `fcmp.ge` | 小数。有 NaN 时只有 `fcmp.ne` 为真 |

**小数**

| 指令 | 含义 |
|---|---|
| `fadd` `fsub` `fmul` `fdiv`，`fneg` | IEEE 754 |
| `fnearest` `ffloor` `fceil` `ftrunc` | 取整，结果仍是小数。`fnearest` 是"四舍六入五取偶" |

**转换**

| 指令 | 含义 |
|---|---|
| `sext.T v`、`uext.T v` | 整数扩展到更宽的 `T`（有符号 / 无符号） |
| `itrunc.T v` | 整数截断到更窄的 `T` |
| `fpromote v` / `fdemote v` | `f32` → `f64` / `f64` → `f32` |
| `stof.T v`、`utof.T v` | 整数（有符号 / 无符号）→ 小数 `T` |
| `ftos.T v`、`ftou.T v` | 小数 → 整数 `T`，向零取整；NaN 或超出范围时断线（降级生成 `narrow`、`round` 时先检查范围，返回 `RangeErr`） |
| `bitcast.T v` | 同样大小的整数和小数之间按位转换 |
| `ptoi v` / `itop v` | `ptr` ↔ `i64` |

**其他**

| 指令 | 含义 |
|---|---|
| `select c, a, b` | `c`（`i8`）不为 0 取 `a`，否则取 `b` |
| `load.T p, off` | 从 `p + off` 读一个 `T`（`off` 是常数） |
| `store v, p, off` | 把 `v` 写到 `p + off` |
| `memcpy dst, src, n` | 复制 `n`（`i64`）字节，不能重叠 |
| `memset dst, b, n` | 填 `n` 个字节 `b`（`i8`） |
| `memcmp a, b, n` | 比较 `n` 个字节，结果 `i32`：`-1`、`0`、`1` |
| `call @f(参数...)` | 调用 `local` 或 `extern` 函数，结果个数与签名一致：`v1, v2 = call @f(v3)` |
| `call_ptr (类型...) -> (类型...) p(参数...)` | 按给出的签名调用地址 `p` 处的 `local` 函数（闭包） |
| `host.名字 ...` | 宿主操作（第 7 节） |

所有内存访问都不要求对齐；降级尽量按自然对齐访问。

### 8.5　终结指令

| 指令 | 含义 |
|---|---|
| `jump b(参数...)` | 跳到块 `b` |
| `brif c, b1(...), b2(...)` | `c`（`i8`）不为 0 跳到 `b1`，否则跳到 `b2` |
| `switch v, b默认(...), [n: b(...), ...]` | `v`（整数）等于某个 `n` 时跳到对应的块，否则跳到默认块。`n` 按 `v` 的位宽截取后比较：`i8` 的 `-1` 和 `255` 是同一个值，同时出现算重复（X1002） |
| `return 值...` | 返回，值的个数和类型与签名一致 |
| `fail text, len` | **断线**：`text`（`ptr`）、`len`（`i64`）是原因。这根线停止运行，它的效应按相反顺序撤销（与 X 的 `fail` 相同） |
| `cancel` | **放弃**：不再继续当前这次调用，回到最近的宿主边界（宿主正在调用的 `entry`、`step`、`branch`、`thunk` 函数）。宿主撤销这次调用登记的效应，释放它的临时主人 |

隐含的断线（溢出、除以零、`ftos` 越界）的原因文字由代码生成决定，要能看出是哪一种。

`fail` 和 `cancel` 都不返回。代码生成可以用陷入加宿主恢复来实现它们（与现有的故障隔离相同），也可以用别的办法，只要效果相同。

---

## 9　文本格式

### 9.1　总体

- UTF-8。`//` 到行尾是注释。一行一项，缩进不影响含义。
- 名字：`@` 开头的是函数和数据，后面是字母、数字、`_`、`.`；函数（包括 `extern func`）和数据共用一个名字空间（它们都是镜像里的符号）。块名是小写字母开头、不带 `.` 的标识符（`b0`、`loop`）；值是 `v` 加数字（`v12`），不带多余的前导零。
- 数字：十进制，或 `0x` 开头的十六进制；可以带负号。
- 字符串：双引号，转义有 `\\`、`\"`、`\n`、`\t`、`\r`、`\0`、`\u{十六进制}`。

### 9.2　顺序

```
xir 0.1
unit "全名" [library]
(type | iface | membrane | data | extern)*
strand { ... }        // 库单元没有，线单元必须有
func ...*
```

打印时按上面的顺序，各部分之间空一行；读入时 `xir`、`unit` 两行必须在最前面，其余各部分的顺序不限。

### 9.3　类型表

```
type "acme_canvas.Gray8" record size 8 align 8 {
    pixels: "List[U8]" @0
}
type "acme_canvas.Rev" distinct "U64"
type "acme_canvas.Conflict" choice size 16 align 8 {
    stale(current: "acme_canvas.Rev" @8)
}
type "photo_tools.AskErr" choice size 4 align 4 {
    timeout
    refused
}
```

`choice` 分支里字段的偏移是从整个值的开头算起的。

### 9.4　其他声明

```
data @s.relight = "relight"
data @blob = bytes "00ff10"
extern func @std.text.join(ptr, ptr, i64) -> (ptr)
```

### 9.5　函数

```
func @名字(参数类型, ...) -> (返回类型, ...) [entry | step | branch | thunk] {
入口块(v0: 类型, ...):
    指令
    ...
    终结指令
其他块(...):
    ...
}
```

完整的例子见 [xir-examples/](xir-examples/)。

---

## 10　校验

`x xir 文件...` 读入文本格式并校验，`x xir --print 文件` 再按规范的格式打印出来。错误码：

| 码 | 含义 |
|---|---|
| X1001 | 文本格式错误；类型文本不是规范写法（3.4）；自己定义的类型没写全名 |
| X1002 | 名字重复：函数和数据、类型、接口、膜、成员、参数、字段、分支、工具、块、值、`switch` 的分支值 |
| X1003 | 引用了不存在的东西：函数、数据、块、接口、膜、依赖键、成员、字段 |
| X1004 | 类型不符：指令的操作数、跳转的参数、返回值、调用的参数；宿主操作引用的依赖或成员种类不对（例如用 `host.call` 调用 `act` 成员、对只读的膜字段 `host.field_write`） |
| X1005 | 个数不符：调用的参数和结果、指令的结果、跳转的参数、返回值、入口块的参数 |
| X1006 | 值在使用的地方不可用：没有定义，或者定义处不支配使用处 |
| X1007 | 块没有以终结指令结尾，或者终结指令后面还有指令；函数没有块；入口块作了跳转目标 |
| X1008 | 函数的种类和签名不符（8.2）；库单元里有 `entry`、`step` 函数（4.1）；线的头部引用的函数种类不对；交给 `host.undo`、`host.after_quiet`、`host.pay`、`host.together` 的函数种类不对（值直接来自 `func @名字` 时检查） |
| X1009 | 指令用错了地方：`host.timer` 不在 `step` 函数里；库单元里用了 `host.state`（4.1）；`call`、`call_ptr` 了不是 `local`（`call` 也可以是 `extern`）的函数 |
| X1010 | 布局不符：类型表的大小、对齐、偏移与第 3 节算出的不同；类型直接或间接包含自己；帧、状态区的大小或对齐无效；类型表里缺少用到的类型；内置类型写进了类型表；膜字段的类型不能放进共享内存、偏移没有对齐或字段重叠（5.3） |
| X1011 | 线的头部有误（第 6 节的规则）；线单元没有线的头部，或者库单元写了线的头部（4.1）；`host.act`、`host.field_write` 用到的成员、字段没有在线的头部用 `act`、`write` 声明 |
| X1012 | 立即数超出范围：常数、`switch` 的分支值装不下，`slot` 的对齐不是 1 到 4096 之间的 2 的幂，大小、偏移为负 |
| X1013 | 不支持的版本 |
| X1014 | 测试用的宿主操作写在了测试单元以外（14.4） |
| X1015 | `remote` 接口有 `act` 成员或 `uses pay` 的成员，用到了 `Preview`，或者用到的自己定义的类型超过 256 个（remote.md 第 7 节） |

读入时（第 9 节）就能发现的错误（X1001、X1013，以及块的终结指令的 X1007、写不下的数字的 X1012）报出后，不再做其余的校验，免得一个写法错误引出一串连带的错误。

这些码只出现在 XIR 上，不会出现在 `x check` 对 X 源码的诊断里。

`x cases` 也接受 `.xir` 用例（tests/README.md）。

---

## 11　与 ABI 的关系（待 Codex 确认）

现有的 ABI v4 只覆盖本文的一部分。XIR 需要 ABI v5 补上的地方：

| XIR | ABI v4 | 需要 |
|---|---|---|
| 所有宿主调用的函数都带隐含参数 `host` | `InverseFn(data)`、`ToolFn(data, i64)` 不带 | 统一成 `(host, ...)` |
| `entry` 的 `(this, args, ret) -> i32` | `ToolFn` 固定 `i64 -> i64` | 按参数记录传参 |
| `host.call` / `host.act` 经调用队列 | 消费方直接调用函数指针 | 新的宿主操作 |
| `host.together`、`host.pay`、`host.sleep`、`host.timer` | 只有 `waker` / `wake` | 新的宿主操作 |
| `host.owner_*`、`host.free` | 只有 `alloc`（卸载时整块回收） | 主人与提前释放 |
| `host.report` | 无 | 草稿、提交失败的原因 |
| `host.field_read` / `host.field_write` | 无 | 膜字段 |
| `host.trial*`、`host.after_quiet` | 无 | 撤销点、静止后执行 |
| 工具的参数类型 | 无 | 类型表交给宿主（链接时写进镜像） |
| `fail`、`cancel` | 只有 panic 的约定（`PANIC_MAGIC`） | 两种出口分别怎样交给宿主 |
| 线头部的 `act`、`write`、`during` | R2 的 `Plan` | 链接时写进描述符 |

---

## 12　降级的约定

降级（M3，`compiler/lower`，命令 `x lower`）把类型检查通过的程序翻译成 XIR。本节写下降级生成的 XIR 的约定：代码生成和链接需要知道的部分，以及读降级结果时用得到的命名规则。

### 12.1　生成哪些单元

| 单元 | 内容 |
|---|---|
| 每个模块一个库单元 `unit "模块的全名" library`（模块全名按 3.4 转写，下同） | 模块里每个**非泛型**的顶层函数，以及 act 的 forward 和 backward。不含测试文件（`_test.x`）。模块里没有这样的函数时不生成 |
| 每根线一个线单元 `unit "线的全名"` | 线的头部、织入体、`during` 体、工具、`provide` 的成员，以及它们直接或间接用到的全部 `local` 函数（4.1） |

线里没被用到的非泛型 `fn`、`act` 也会降级，以便尽早报出不支持的写法。泛型函数只在用到的地方按实际类型生成实例（单态化）。

`x lower 文件或目录... [--out 目录]`：先做和 `x check` 一样的检查，有错误时不降级；否则把每个单元写成 `目录/单元名.xir`（不写 `--out` 时打印出来）。生成的每个单元都经过第 10 节的校验，没通过算降级的缺陷，报告为 `<降级生成的 unit>` 的诊断。依赖的包里的线也一起降级（modules.md 1.4、net.md 第 3 节）。写 `--tests` 时（`x test` 也这样降级）再降级测试文件里的线，并为每个有测试的模块生成测试单元 `模块全名.tests`（第 14 节）；只有 `xir 0.2` 有测试单元。

### 12.2　函数的名字

| 函数 | 名字 |
|---|---|
| 顶层函数、act 的 forward | `@模块.名字`，例如 `@photo_tools.relight.lift` |
| act 的 backward | `@模块.名字.backward` |
| 方法 `fn (p: Point) dist(...)` | `@模块.类型.名字`，例如 `@geometry.Point.dist`；`Point.origin()` 这样的类型函数相同 |
| 泛型函数的实例 | 后面加 `.` 和实际类型的编码，例如 `@gen.Stack.push.I64_a9268386`。编码：实际类型的规范文本（3.4，几个类型参数用 `, ` 隔开）里字母、数字以外的字符换成 `_`（连续的合成一个，去掉两头的），再接 `_` 和这段文本的 FNV-1a 32 位哈希（8 位小写十六进制）。辅助函数的类型编码相同 |
| 线的成员 | `@线的全名.名字`，backward 是 `.backward` |
| 宿主调用的入口 | 成员名后加 `.entry`，backward 的入口是 `.backward.entry`；工具是 `@线.工具.entry`，返回 `Preview[T]` 的工具是 `.draft` 和 `.apply` |
| 织入体、`during` 体 | `@线.weave`、`@线.during.键`，嵌套的 `during` 是 `@线.during.外层键.内层键` |
| 闭包（`together` 的分支、`pay` 的体、撤销、补偿、`after quiet`） | 所在函数名后加 `.k` 和序号，例如 `@st.Store.during.other.k1`；本地 act 的撤销函数是 `@….backward.undo` |
| 会等待的函数的 `step local` 版本（v0.2，12.6） | 普通版本的名字后加 `.step`，例如 `@shop.Shop.buy.step`；backward 的是 `.backward.step` |
| 辅助函数 | `@x.clone.类型编码`（深复制）、`@x.eq.类型编码`（比较相等）、`@x.fmt.类型编码`（插值的写法）、`@x.rt.名字`（固定的辅助函数，源码在 `compiler/lower/src/rt.xir`） |

### 12.3　外部函数

降级用到下面这些 `extern func`，以及标准库的原生函数（`@native.模块_函数`，调用约定和清单见 [std.md](std.md) 第 2 节），都由标准库的原生部分（`std/native`，Codex）提供。第一个参数 `owner` 是主人：返回的字符串分配在它名下。

| 函数 | 签名（不含隐含参数） | 含义 |
|---|---|---|
| `@native.fmt_f32` | `(owner: ptr, x: f32) -> (ptr, i64)` | 小数的写法，见 types.md 3.2 |
| `@native.fmt_f64` | `(owner: ptr, x: f64) -> (ptr, i64)` | 同上 |
| `@native.str_trim` | `(owner: ptr, data: ptr, len: i64) -> (ptr, i64)` | 去掉两头的空白（Unicode 的 White_Space） |
| `@native.str_upper` | 同上 | 转成大写（Unicode 的默认大小写映射） |
| `@native.str_lower` | 同上 | 转成小写 |

结果是字符串的 `(data, len)`；长度为 0 时 `data` 可以是空地址。

### 12.4　内存与主人

- 普通函数里新建的字符串、列表放在 `host.owner_call` 名下；存进线的字段时深复制到 `host.owner_strand` 名下（types.md 7.1）。
- v0.1：织入体、`during` 体里的临时值放在 `host.owner_strand` 名下，到拆出时才释放。v0.1 接受这个泄漏；v0.2 改放在 `host.owner_call` 名下（12.6）。
- v0.1：跨越 `wait` 的局部变量放在帧里（8.3）；`step` 函数里所有局部变量都放在帧里。v0.2 的做法见 12.6。
- **写在织入体、`during` 体里的 `during`**（grammar.md 6.3）：状态区在字段后面多出几个隐藏位置。每个这样的 `during` 有一个 `i32` 标记，外层的体每次开始执行时清零，执行到这个 `during` 语句时置 1；内层用到的外层局部名字，也在这时存进状态区（值的处理同 `const`）。内层的体开始时先看标记：是 0（外层这一次没执行到它，例如提前 `return` 了）就直接返回 DONE；否则把这些名字从状态区读进自己的帧。
- 撤销、补偿、`after quiet` 的闭包会在本次调用结束后才执行，它们的环境和捕获的值深复制到 `host.owner_strand` 名下；`together`、`pay` 的闭包在本次调用内执行完，环境放在 `slot` 里，捕获的值不复制。

### 12.5　v0.1 不降级的写法

下面的写法通过了类型检查，但降级到 v0.1 的 XIR 还不支持，报 `X1101`（diagnostics.md），在那里生成 `fail`，其余部分照常降级：

- 还没写的标准库模块（`std.fs`、`std.json`，std.md 第 1 节）的函数；
- `reweave` 里换别的线、`retire`、`insert`；`xir 0.1` 里还包括换掉自己（7.6）；
- `Map`，以及 `List` 的 `insert`、`sorted`。

`xir 0.1` 的单元里没有 keep 表和 `migrate`（6.3），`keep` 每次激活都重新求初始值；不报错。

### 12.6　降级到 v0.2（W1.7）

`x lower`、`x build` 默认产出 `xir 0.2`，降级按第 13 节把会等待的代码编译成可以停下的状态机，后端生成 ABI v6 镜像；写 `--xir 0.1` 产出 `xir 0.1`（等待都是阻塞的，后端生成 ABI v5 镜像）。`x cases` 的 `lower` 阶段两个版本都降级、都要通过校验。

**哪些函数是状态机。** "会等待"按 concurrency.md 第 3 节，由检查算出（直接有等待点，或者调用了会等待的函数）。

| 代码 | v0.2 里是 |
|---|---|
| 织入体、`during` 体 | `step`（不写用途），总是 |
| 宿主调用的入口（接口的 `fn` 成员、`act` 的 forward、普通工具），成员会等待时 | `step call`：从帧开头的 `args` 取出参数，调用成员的 `step local` 版本，结果写进 `ret` |
| 会等待的函数、方法、`act` 的 forward、线里的 `fn` 和工具 | 另外生成一个 `step local` 版本（名字后加 `.step`），由状态机调用 |
| 状态机里的 `pay` 的体 | `step body` |
| 状态机里的 `together` 的分支，分支会等待时 | `step branch`；不会等待的分支仍是 `branch` |
| 撤销（`do ... undo`）、补偿、`after quiet` 的闭包，里面会等待时 | `step body`（13.6）；不会等待的仍是 `thunk` |
| 会等待的 `act` backward | 另生成一个 `step local` 版本（名字后加 `.backward.step`）；登记给 `host.undo` 的撤销函数是 `step body`，调用这个版本；宿主调用的 backward 入口是 `step call` |
| 工具会等待时，返回 `Preview[T]` 的工具的草稿和提交 | 都是 `step call`，体直接写在里面 |

不是状态机的代码（不会等待的入口、`thunk`、普通函数）调用会等待的函数时，调用的是它的普通版本，里面的等待照旧阻塞（13 节开头）。会等待的函数的普通版本也照常生成，给这些地方用。

**`step local` 的帧。** 偏移 0 是恢复点；从偏移 8 开始依次放参数，类型和顺序与 `local` 版本的参数相同（内存里的值放地址，`var` 接收者放地址和主人，结果在内存里时第一个是写结果的地址），每个按自己的大小对齐；接着放机器值的结果；再往后是函数自己用的部分。调用方在 `host.owner_call` 名下 `host.alloc` 这块帧（大小等被调用的函数降级完以后填上），存好参数，执行 `call`；做完以后取出结果，`host.free` 这块帧。

**跨越等待的值。** 降级先按普通函数生成，等待处写成"清零等待格（正常执行到这里时）；执行等待指令；还没好就记下恢复点、返回 PENDING"，恢复点由入口块的 `switch` 直接跳到等待指令所在的块。然后：

- `slot` 都换成帧里的一块，执行到这条指令时照样清零（`slot` 在返回 PENDING 时就失效了）；等待格也是这样分配的；
- 从某个恢复点出发、不经过定义就能走到的使用：值算出来时存进帧，用到它的块开头从帧里读出；常量和"帧的地址加常量"在用到的块里重新算。入口块每次执行都会经过，它从帧开头取出的值（参数、`args`、`ret`、`env`）随时可用。

**主人。** v0.2 的织入体、`during` 体里的临时值放在 `host.owner_call` 名下（它活到这次执行结束，7.1），不再放在线的主人名下（W1.5）。存进字段时照旧深复制到线的主人名下。

**`together` 的快照**（13.5）：线有状态区时，在 `host.owner_call` 名下复制整个状态区，字段里堆上的部分逐个深复制；没有状态区时传空地址。

**`hold`**：写成 `host.hold` / `host.hold_end`。从块里用 `return`、`?`、`break`、`continue` 离开，或者 `require` 不满足跳到 `trial` 的失败处时，先关掉这些出口越过的 `hold`。

**`stateless`**：线没有字段、也没有隐藏位置（12.4）时写上。

---

## 13　可以等待的调用（v0.2，W1）

v0.1 里只有织入体、`during` 体是状态机；调用（`entry` 函数）一口气执行到底，等待时阻塞工作线程，也一直占着线的执行权。v0.2 让会等待的代码都能写成状态机，停在等待点时交出执行权（[concurrency.md](concurrency.md) 第 4 节）。

本节按 Codex 的评审（需求单 009 的回单）修订，2026-12-20 定稿。

**v0.1 的写法全部保留**：`entry`、`branch`、`thunk`、`local` 函数里的等待照旧阻塞，含义相当于整段包在 `hold` 里。`xir 0.1` 的文件完全按 v0.1 的规则读，现有的降级结果和代码生成不用改。

### 13.1　`step` 函数的用途

v0.2 的 `step` 函数在 `step` 后面写**用途**。宿主看用途决定帧的开头怎么填、结果怎么解释，不再从函数地址或帧的大小去猜。

| 写法 | 用途 | 谁执行 | 帧的开头（宿主或调用方填写） | 帧至少 |
|---|---|---|---|---|
| `step` | 织入体、`during` 体（同 v0.1） | 宿主 | `@0` 恢复点 | 4 字节 |
| `step call` | **调用**：接口的 `fn` 成员、`act` 的 forward 和 backward、工具、草稿、提交 | 宿主，每次调用一个激活 | `@0` 恢复点，`@8 this`，`@16 args`，`@24 ret`（含义同 `entry`，8.2） | 32 字节 |
| `step branch` | `together` 的分支 | 宿主，每个分支一个子激活 | `@0` 恢复点，`@8 env`，`@16` 序号（`i64`） | 24 字节 |
| `step body` | `pay` 的体；撤销、补偿、`after quiet` 的闭包 | 宿主，一个子激活 | `@0` 恢复点，`@8 env` | 16 字节 |
| `step local` | 局部的可等待函数 | 别的 `step` 函数用 `call` 调用 | `@0` 恢复点；参数、结果的位置由降级安排 | 4 字节 |

- 宿主分配的帧都清零，偏移 0 是 `i32` 恢复点（8.3）。帧的对齐至少是 8（`step`、`step local` 至少是 4）。
- **帧的大小写在函数上**：`func @f(ptr) -> (i32) step call frame S align A`。织入体、`during` 体的帧仍然可以只写在线的头部（v0.1）；两处都写时必须相同。其余 `step` 函数必须写。
- **宿主从哪里拿到 `step` 函数**：

  | 位置 | 可以是 |
  |---|---|
  | 头部 `tool` 行的 `entry @f`、`draft @f`、`apply @f` | `entry` 或 `step call` |
  | 接口结构（5.2）的字段（`func_addr` 取的地址） | `entry` 或 `step call` |
  | `host.together` 的 `f` | `branch` 或 `step branch` |
  | `host.pay`、`host.undo`、`host.after_quiet` 的 `f` | `thunk` 或 `step body` |
  | 头部的 `weave`、`during` 行 | `step` |

  直接写出的引用由校验检查（X1008）。接口结构的字段到运行时才填，宿主用镜像里的函数表（13.9）核对地址确实是本镜像里用途相符的入口。
- **`step local` 只能被直接 `call`**：`v = call @f(frame)`，不能用 `func_addr` 取地址，也不能交给宿主。`frame` 由调用方准备，通常是调用方自己帧里的一块（递归时用 `host.alloc` 在 `host.owner_call` 名下为每一层分配），第一次调用之前清零。结果是 `0` 时接着往下执行；是 `1` 或 `2` 时，调用方保存自己的恢复点、原样返回。醒来以后宿主从最外层的 `step` 函数重新执行，调用方按恢复点回到这条 `call`，用同一个帧再调用一次；参数的计算和这条 `call` 之前的效应不会重做。只有 `step` 函数能 `call` `step` 函数。
- **库单元**（4.1）可以有 `step branch`、`step body`、`step local`：库函数里的 `together`、`pay` 也要用到它们。`step call` 和不写用途的 `step` 只出现在线单元里。

### 13.2　激活与执行权

- 一次调用、一次织入体或 `during` 体的执行是一个**根激活**。它调用的 `step local`、它的 `pay` 的体、它触发的撤销的体，都和它顺序执行，算同一个激活链：**共用根激活的执行权和 `hold` 计数**。体停下时按根激活的规则交出或不交出执行权（根激活在 `trial`、`hold` 里就不交出）。
- **`together` 的分支不取得执行权。** 分支只读快照（13.5），不写字段（X0430），所以不需要执行权，也不会因为等执行权而卡住父激活。分支调用的局部函数、分支里的 `pay` 的体也看这份快照；分支里嵌套的 `together` 直接沿用这份快照。分支调用别的线时，对方用它自己的状态区和执行权。
- **`hold` 只对持有执行权的激活链起作用。** 在 `together` 的分支里、在没有状态的线里，`host.hold` 和 `host.hold_end` 照样配对计数，但没有作用。
- 子激活从不排队等父激活的执行权，所以父激活在 `trial`、`hold` 里启动子激活不会自己卡住自己。
- 子激活与父激活共用 `host.owner_call`，`host.alloc` 可以从多个分支同时调用（7.1）。

### 13.3　`step` 函数的返回值

| 值 | 名字 | 宿主怎么做 |
|---|---|---|
| `0` | DONE | 激活结束 |
| `1` | YIELD | 让出工作线程，**不交出执行权**（concurrency.md 4.6），尽快再执行 |
| `2` | PENDING | 停在等待点：交出执行权（`trial`、`hold` 里和撤销期间除外，13.6）；等的东西到了再执行 |
| `3` | ERROR | 只用于 `step branch`：用 `?` 传出了错误（相当于 `branch` 函数返回 `1`） |

### 13.4　等待指令的新写法：等待格

`xir 0.2` 文件里的 `step` 函数（任何用途），会等待的宿主操作都多写最后一个参数 `cell`：一块 16 字节、按 8 对齐的空间，叫**等待格**。

| 操作 | 参数 | 结果 | "还没好"时 |
|---|---|---|---|
| `host.call 键.成员, args, ret, cell` | `ptr` `ptr` `ptr` | `i32` | `3` |
| `host.act 键.成员, args, ret, cell` | `ptr` `ptr` `ptr` | `i32` | `3` |
| `host.pay tokens, nanos, f, env, cell` | `i64` `i64` `ptr` `ptr` `ptr` | `i32` | `3` |
| `host.together n, limit, f, env, snap, cell` | `i64` `i64` `ptr` `ptr` `ptr` `ptr` | `i64` | `-3` |
| `host.sleep nanos, cell` | `i64` `ptr` | `i32` | `3` |
| `host.trial_undo m, cell` | `i64` `ptr` | `i32` | `3`；撤销完返回 `0` |

其余结果的含义与 v0.1 相同（7.2、7.3）。`snap` 见 13.5。

用法：

1. 降级在**第一次**执行等待指令之前把等待格清零。帧开始时是零；循环里下一轮执行到同一处时，要在等待指令之前重新清零。
2. 执行等待指令。等待格是零时，宿主开始这次等待：先登记唤醒，再发起操作，然后把记号（两个不透明的 64 位数）写进等待格。马上就有结果就返回结果，否则返回"还没好"。
3. 返回"还没好"时，函数把恢复点设成**这条等待指令**，保存之后要用的值，返回 `2`（PENDING）。
4. 醒来以后从恢复点重新执行**同一条指令**，这时不清零等待格。宿主凭等待格认出是哪次等待，**只查询，不再发起**（不重新提交请求、不重算预算的起点、不再登记 backward）：有结果了就返回结果，并把等待格清零；还没好就再返回"还没好"。多余的唤醒没有害处，`host.sleep` 也不会因此提前结束。
5. 结果取走（包括马上完成和出错）时宿主把等待格清零。激活结束（做完、`cancel`、`fail`、被取消）时，宿主丢弃它还没取走结果的等待，并让之后到来的通知失效。

在 `xir 0.2` 文件里：`step` 函数里必须用带 `cell` 的写法，不能用 `host.timer`（等待一段时间用 `host.sleep nanos, cell`）；`entry`、`branch`、`thunk`、`local` 函数里必须用不带 `cell` 的写法（X1009）。这些指令和 v0.1 一样是取消点（7.5）。

**跨越等待的内存。** `slot` 在函数返回时就失效了（8.3），而 `step` 函数每次返回 PENDING 都是一次返回。所以 `step` 函数里等待指令的 `args`、`ret`、`env`、`snap`、`cell`，以及它们指向的内容，必须放在帧里或 `host.owner_call` 名下，不能来自 `slot`（X1009 检查直接来自 `slot` 的值）。普通返回值留到调用方取走，草稿留到提交或放弃，`host.act` 的参数和结果按 7.2 留到 backward 用完；跨线传的值在对方的主人释放之前复制。

### 13.5　`together` 的快照

`host.together` 的 `snap` 是空地址，或者一份状态区的快照。不为空时，分支里（包括分支调用的局部函数和 `pay` 的体）的 `host.state` 返回 `snap`，而不是本线的状态区，所以分支读到的字段是块开始时的值（concurrency.md 7.4）。块执行期间别的调用可能在改字段，分支看不到这些修改，也就没有数据竞争。

快照由降级生成：在 `host.owner_call` 名下复制整个状态区，并深复制分支（直接或经由调用的函数、捕获的可变别名）会读到的列表等可变部分。分支不能写字段（X0430），所以快照只读。**只有分支确定不读字段时才能传空地址**；传了空地址的分支里执行 `host.state` 时断线。

### 13.6　撤销也可能等待

撤销函数（`act` 的 backward、`do ... undo`、补偿、`after quiet`）里可能调用别的线，所以也可能等待：

- `host.undo`、`host.after_quiet` 的 `f` 可以是 `step body`，帧的开头同 `pay` 的体。
- `step` 函数里的 `trial` 失败时用 `host.trial_undo m, cell`：宿主按相反顺序逐个执行撤销，执行到会等待的就停下，返回 `3`；全部撤销完返回 `0`。某一项被取消时，按 7.5 接着撤下一项。
- **撤销期间不交出执行权**，直到撤销完：`trial` 失败时本来就在 `trial` 里；宿主发起的撤销（`together` 失败、`pay` 超出预算、`during` 退出、拆出、依赖断开）也一样。
- 宿主等撤销全部完成，才交付最终的结果（`pay` 的 `1`、`together` 的 `k`），才让 `during` 退出完成、让拆出卸载镜像。

`entry`、`thunk` 等 v0.1 的函数里，撤销照旧阻塞地执行。

### 13.7　`hold`

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.hold` | | | `hold` 开始：之后等待时不交出执行权 |
| `host.hold_end` | | | 结束最近一个 `hold` |

- 可以嵌套，宿主按激活链计数（13.2），计数随激活保存。
- 降级保证配对：从 `hold` 块正常走出、用 `?`、`return`、`break`、`continue` 离开时，都先执行 `host.hold_end`。`step local` 函数里的 `hold` 在函数返回前配对，不能指望根激活结束时的兜底。
- 激活链结束（做完、`cancel`、`fail`、被取消）时，宿主清掉它没结束的 `hold`。
- 任何种类的函数里都可以用。`entry` 这类阻塞的函数本来就不让出，在那里不起作用。

### 13.8　没有状态的线

线的头部可以写一行 `stateless`：这根线没有 `var`、`keep`，也没有降级加的隐藏位置（12.4），宿主可以让它的多个激活同时执行（concurrency.md 4.5）。写了 `stateless` 时状态区的大小必须是 0（X1011）。宿主从镜像里读这个标记，不凭状态区的大小推断。

### 13.9　例子

工具 `buy(item)` 把参数原样转交给 `pay.charge`，结果也原样返回：

```
func @shop.Cashier.buy(ptr) -> (i32) step call frame 48 align 8 {
b0(v0: ptr):
    v1 = load.i32 v0, 0
    switch v1, start, [1: again]
start:
    v2 = iconst.i64 0
    store v2, v0, 32
    store v2, v0, 40
    jump again
again:
    v3 = load.ptr v0, 16
    v4 = load.ptr v0, 24
    v5 = iconst.i64 32
    v6 = padd v0, v5
    v7 = host.call pay.charge, v3, v4, v6
    switch v7, cancelled, [0: done, 3: pending]
pending:
    v8 = iconst.i32 1
    store v8, v0, 0
    v9 = iconst.i32 2
    return v9
done:
    v10 = iconst.i32 0
    return v10
cancelled:
    cancel
}
```

帧的 `32..48` 是等待格。恢复点 `1` 回到 `again`，重新执行同一条 `host.call`。参数和返回槽是宿主填在帧开头的 `args`、`ret`，它们由宿主保留到这次调用结束，可以直接交出去。

### 13.10　文本格式与校验的增补

- 版本行写 `xir 0.2`。读入时接受 `0.1` 和 `0.2`，单元记住自己的版本，打印时照写。本节的写法只能出现在 `0.2` 的文件里（X1013）。
- 函数：`func @名字(ptr) -> (i32) step [call | branch | body | local] [frame S align A] { ... }`。
- 线的头部：可以写 `stateless`。
- **X1008**：13.1 表里的位置引用了用途不符的函数，例如 `tool` 行指向 `step branch`、`host.pay` 的 `f` 是 `step call`、`host.together` 的 `f` 是 `step body`。
- **X1009**：`xir 0.2` 的 `step` 函数里用了不带 `cell` 的等待指令或 `host.timer`，或者别的函数里用了带 `cell` 的；`step` 函数以外 `call` 了 `step` 函数；`call` 了用途不是 `local` 的 `step` 函数；`func_addr` 取了 `step local` 的地址；`step` 函数里等待指令的参数直接来自 `slot`。
- **X1010**：`step` 函数的帧没写、小于 13.1 的下限或对齐不够；函数和头部写的帧不同；函数的签名不是 `(ptr) -> (i32)`。
- **X1011**：写了 `stateless`，状态区的大小却不是 0。

### 13.11　要 ABI 补上的地方（Codex）

按 Codex 的建议：`xir 0.1` 继续生成 ABI v5 镜像，`xir 0.2` 生成 **ABI v6**，宿主两种都能加载。

| XIR v0.2 | 需要 |
|---|---|
| `step call` / `branch` / `body` | 镜像里的函数表：入口地址、用途、帧的大小和对齐；链接时防止不同的入口因机器码相同被合并到同一个地址。每份镜像一张，卸载时一起失效 |
| 带 `cell` 的等待指令、`host.trial_undo m, cell` | 新的宿主操作号，追加在末尾；沿用 v5 的六字参数区。"还没好"的 `3` / `-3` 写回参数区，宿主操作本身返回成功，非 `0` 仍然是陷入 |
| `host.together` 的 `snap` | 分支激活链里的 `host.state` 返回它；为空时 `host.state` 断线 |
| `host.hold`、`host.hold_end` | 新的宿主操作 |
| `stateless` | 写进描述符 |
| 7.1 的 `host.owner_call`、`host.free` | 临时主人活到激活结束；线主人名下的内存延迟回收 |
| v5 和 v6 的线互相调用 | 跨线调用都经过宿主，由宿主按双方的版本转接；转接不了的组合在绑定时拒绝，并说明原因，不能按同一个签名直接跳过去 |

## 14　测试单元（v0.2，排期 T4）

> 2026-12-21 按 Codex 在需求单 022 回单里的评审定稿。语言层见 [testing.md](testing.md)。只在 `xir 0.2`。

### 14.1　单元

每个有测试文件的模块降级成一个测试单元：

```
xir 0.2
unit "counter.tests" test

iface "counter.Count" @1 {
    fn value() -> "I64"
}

target t0 "counter.Counter" {
    tool bump(by: "I64") -> "I64"
    give count "counter.Count" @1
}
target t1 "counter.FakeStore" {
}

test "加一以后能读到" @counter.tests.0 at "counter/counter_test.x:22:1"
expect 0 at "counter/counter_test.x:26:5" "c.count.value() == 3" {
    show "c.count.value()" "I64" at 0
}
```

| 头部 | 含义 |
|---|---|
| `unit "模块全名.tests" test` | 测试单元。和库单元一样没有线的头部、没有状态区（不能用 `host.state`，X1009），用到的函数都复制在单元里（第 1 节） |
| `iface` | `host.serve` 用到的接口，写法同第 5 节 |
| `target tN "线的全名" { ... }` | `weave` 用到的线。块里列出这个测试单元用到的它的工具（签名写法同 6.1 的 `tool` 行，不写函数）和 `give` 键，是线的成员的子集。织入时宿主按全名找镜像，核对镜像里确有这些工具、签名相同，`give` 的键、接口和主版本相同、接口指纹相同；镜像多出别的成员没关系。不符时织入失败 |
| `test "说明" @函数 at "文件:行:列"` | 一个测试，按出现的顺序从 0 编号（`xtest --test` 用这个序号）。函数是 `step call`（13.1）：帧头和别的 `step call` 相同，`this`、`args`、`ret` 都是空指针；返回 `0` 表示做完，`cancel` 表示失败 |
| `expect 编号 at "位置" "源码" { show "源码" "类型" at 偏移 ... }` | 一个 `expect`（顶层的 `and` 拆开以后各自一个）。编号在单元里从 0 连续编号。`show` 是失败时显示的值：它在值记录里的偏移和规范类型（3.4），类型写进类型表（3.5）。可以没有 `show` |

单元里各种头部行的顺序照原样保留（`x_xir::Unit` 的 `targets`、`tests`、`expects` 按出现的顺序）。代码生成把测试单元做成只有测试宿主能运行的镜像（`模块全名.tests.xs`），普通的宿主拒绝加载。

### 14.2　测试用的宿主操作

只能写在测试单元的函数里（X1014）。前五个会等待，是取消点（7.5）：在 `step` 函数里写等待格（13.4），还没好时返回 `3`；在不是状态机的函数里不写等待格，阻塞地等（测试文件里的普通函数，被状态机以外的代码调用时）。`host.expect_fail` 不等待。

| 操作 | 参数 | 结果 | 含义 |
|---|---|---|---|
| `host.weave tN, out [, cell]` | `ptr` `ptr` | `i32` | 织入线 `tN`。它的依赖都有时，等织入体第一次执行完；缺依赖时不等，句柄先是**没有激活**的，以后有了提供方再照常激活。句柄（`i64`）写到 `out`。`0` 成功；非 `0` 表示织入失败（找不到镜像、核对不符、织入体断线或 `cancel`）或这个测试被取消，宿主记下原因 |
| `host.remove h [, cell]` | `i64` `ptr` | `i32` | 先按相反顺序执行这个测试的账本里指向 `h` 的逆操作（见下），再拆出 `h` 的线，照常撤销。`h` 已经拆出时什么也不做。`0` 做完；非 `0` 表示这个测试被取消 |
| `host.tool tN.工具, h, args, ret [, cell]` | `i64` `ptr` `ptr` `ptr` | `i32` | 用参数记录调用工具（经过它的 `entry`，8.2；`args`、`ret` 的布局同工具的入口）。`0` 成功；非 `0` 表示参数不满足限制、工具 `cancel` 了、线没有激活或已经拆出、线断线，或者这个测试被取消，宿主记下原因 |
| `host.serve tN.键.成员, h, args, ret [, cell]` | `i64` `ptr` `ptr` `ptr` | `i32` | 调用 `h` 用 `give 键` 提供的接口成员，经它的调用队列。成员是 `act` 时，它的逆操作登记到这个测试的账本。结果同 `host.call`；非 `0` 时宿主记下原因 |
| `host.tool_json h, name, args, ret [, cell]` | `i64` `ptr` `ptr` `ptr` `ptr` | `i32` | 像模型那样调用：`name`、`args` 指向 `String`；`ret` 指向 24 字节的 `{ status: i64 @0, text: String @8 }`，由宿主写入。`status`：`0` 成功（`text` 是结果的 JSON）；`1` 参数不合格（JSON 解不开或不满足限制）；`2` 工具 `cancel` 了，或者工具返回 `Preview`（测试里还不能调用）；`3` 没有这个工具；`4` 线没有激活或已经拆出。`text` 在 `1`、`2`、`4` 时是原因。线断线**不**变成 `status`：返回非 `0`，测试失败。这个测试被取消时也返回非 `0` |
| `host.expect_fail 编号, vals` | `i64` `ptr` | | `expect` 不成立：`vals` 指向这个 `expect` 的值记录。宿主按 `show` 的类型把各个值编码成 JSON（agent.md 第 2 节），不能编码的显示占位文字，记下来。随后函数 `cancel` |

- **句柄**是宿主给的不透明整数，只在这个测试里有效。
- **结果的内存**：`host.tool`、`host.serve`、`host.tool_json` 写进 `ret` 的堆上内容分配在这个测试的临时主人名下（`host.owner_call`），一直有效到测试结束；提前 `remove` 以后也能读。
- **账本**：测试直接调用的 `act`（`host.serve`）的逆操作，按调用的顺序记在这个测试的账本里。
- **收尾**：测试函数返回、`cancel` 或断线以后，宿主先按相反顺序执行账本里剩下的逆操作，再按织入的相反顺序拆出这个测试织入的、还在的全部线；最后检查没有遗留的映射、主人和草稿。
- **并发**：第一版的测试按顺序装配：`together` 的分支里不能 `weave`、`testing.remove`（X0474）。

### 14.3　值记录

`expect` 不成立时，降级在一块临时内存里按 `show` 的偏移放好各个值（布局按第 3 节），交给 `host.expect_fail`。

**`show` 的值在失败时一定已经求过值**，宿主不用区分"没有求值"：降级只为下面这些比较的两边生成 `show`（testing.md 第 2 节），它们在 `expect` 不成立时一定都执行过——

- 拆开以后的一个 `expect` 本身是比较；
- 它是 `a or b or ...`：各项里本身是比较的那些（`or` 不成立时每一项都求过值）；
- 它是 `not a`，`a` 本身是比较。

字面量、常量不生成 `show`；同一段源码只生成一个。值只求一次，不会为了显示再算一遍。

### 14.4　校验

- `test` 单元只能是 `xir 0.2`（X1013），不能有线的头部（X1011）；
- `target` 的名字不重复；`expect` 的编号从 0 连续（X1011）；
- `test` 行引用的是 `step call` 函数（X1008）；
- `host.weave` 引用的 `target`，`host.tool`、`host.serve` 引用的工具、键和成员，要在对应的 `target` 块里声明，`host.serve` 的接口要在单元里声明（X1003）；用 `host.serve` 调用 `act` 以外的写法照 `host.call` 检查（X1004）；
- `host.expect_fail` 的编号要有对应的 `expect`（X1003）；
- `show` 的类型要在类型表里（X1003），偏移按类型对齐（X1010）；
- 测试用的宿主操作写在测试单元以外报 X1014。

---

## 附录 A　版本

| 版本 | 日期 | 内容 |
|---|---|---|
| v0.1 草案 | 2026-12-19 | 第一版，等 Codex 确认第 7、8、11 节。同日补充：库单元（4.1）、`slot` 每次执行都清零、第 12 节降级的约定；按 Codex 在需求单 005 回复里的意见补充：登记的内存活多久（7.2）、谁来扣 token、负的预算和时长（7.3）、撤销时的取消（7.5）、`switch` 按位宽判重（8.5） |
| v0.2 | 2026-12-20 | 排期 W1：可以等待的调用（第 13 节）：`step` 函数写用途（call / branch / body / local）、等待格、`together` 的快照、撤销也可以等待（`host.trial_undo m, cell`）、子激活与执行权、`hold`、`stateless`；12.6 降级到 v0.2 的约定；临时主人活到整次激活结束、线主人名下的内存延迟回收（7.1、7.2）；`trial` 期间不交出执行权（7.2）；库单元可以有 `step branch` / `body` / `local`（4.1）。12-19 的草案按 Codex 的评审（需求单 009 回单）修订后定稿 |
