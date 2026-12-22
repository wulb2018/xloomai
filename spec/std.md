# X 的标准库

版本：v0.1 草案（2026-12-20，排期 T3；2026-12-21 时钟改由宿主提供，见第 2 节；同日增加 `std.text` 的 `decode`、`decode_lossy` 和第 7 节 `std.net`，排期 N1；2026-12-22 增加第 8 节 `std.upgrade`，排期 I2）。

本文规定标准库怎样写成、怎样检查和编译（第 1、2 节），以及已经写成的模块（第 3–8 节）。每个函数的完整说明以 `std/x/` 下源码里的文档注释为准，本文列出签名和要点。

## 1　标准库是怎样写成的

- 标准库是 X 写的模块，源码在仓库的 `std/x/`，一个文件一个模块：`std/x/text.x` 是 `std.text`。源码编进编译器，用 `use std.text` 就能用，不需要安装，也不写进 `x.pack`。
- 标准库的函数、类型和别的模块的一样检查：名字要存在、要是 `pub`，参数和结果按签名检查。
- 需要平台能力的函数（数学函数、时钟等）写成**原生函数**，只有签名，没有函数体：

```x
/// 平方根。负数的平方根是 NaN。
pub native fn sqrt(x: F64) -> F64
```

```
NativeFn = [ "pub" ] "native" "fn" IDENT "(" [ Params ] ")" [ "->" Type ] NL
```

`native` 是上下文词（grammar.md 2.4），只在 `fn` 前面有这个意思。原生函数只能写在标准库里，不能有泛型参数，不能写 `uses`，否则报 `X0164`；写了函数体报 `X0020`。原生函数由标准库的原生部分实现（第 2 节）。

已经写成的模块：`std.math`（第 3 节）、`std.text`（第 4 节）、`std.collections`（第 5 节）、`std.time`（第 6 节）、`std.net` 与 `std.testing`（第 7 节）、`std.upgrade`（第 8 节）。

**还没写的模块**：`std.fs`、`std.json` 仍按以前的规则：`use` 它们不报错，通过它们使用的名字不检查，降级报 `X1101`。`std.fs` 和网络一起设计访问授权（排期 N1）；`std.json` 还没有排期（它要用的 `Map` 已经能降级）。

## 2　编译

- 标准库里用 X 写的函数和别的模块的函数一样：用到哪个，降级时就把它（以及它调用的函数，泛型函数按实际类型）复制进单元（xir.md 第 1 节）。
- 调用原生函数时，降级生成对 `extern func @native.模块_函数` 的调用，例如 `math.sqrt` 是 `@native.math_sqrt`，`time` 模块的私有函数 `now_ns` 是 `@native.time_now_ns`。由标准库的原生部分（`std/native`，Codex）提供。调用约定（不含隐含的 `host`，xir.md 8.1）：

  1. 第一个参数是 `owner: ptr`：结果里有字符串、列表等堆上的内容时，分配在它名下；
  2. 结果在内存里（xir.md 第 3 节，不是标量）时，接着是结果槽的地址，函数把结果写进去，不返回值；结果是标量时直接返回；
  3. 然后按顺序是各个参数：标量传值，内存里的值（`String` 等）传地址，大小为 0 的不传。

  例如 `float_ok(s: String) -> Bool` 是 `extern func @native.text_float_ok(ptr, ptr) -> (i8)`。

- 只换个类型、机器表示不变的几个原生函数由降级直接生成，没有 `extern`：`time.from_ns`、`time.to_ns`（`I64` 与 `Duration` 都是 `i64`），`text.code` 和 `text` 的私有函数 `char_of`（`Char` 与 `U32` 都是 `i32`）。
- **时钟由宿主提供。** `time` 的私有函数 `now_ns`、`mono_ns` 在 `xir 0.2` 里降级成宿主操作 `host.now`、`host.mono`（xir.md 7.3），不调用原生函数。镜像只有一条读时钟的路径，读到什么由宿主决定：正式运行的宿主读系统时钟，`x test` 的测试宿主给虚拟时钟，`wait`、`within` 的时间预算也用同一个时钟。`xir 0.1` 仍然调用下表的 `@native.time_now_ns`、`@native.time_mono_ns`。

v0.1 要原生部分提供的函数：

| 函数 | 签名（XIR） | 要求 |
|---|---|---|
| `@native.math_sqrt`、`math_exp`、`math_ln`、`math_log10`、`math_sin`、`math_cos`、`math_tan`、`math_abs` | `(ptr, f64) -> (f64)` | IEEE 754 的结果；NaN、无穷照常传播 |
| `@native.math_pow` | `(ptr, f64, f64) -> (f64)` | 参数顺序 `base`、`power` |
| `@native.math_atan2` | `(ptr, f64, f64) -> (f64)` | 参数顺序 `y`、`x` |
| `@native.text_float_ok` | `(ptr, ptr) -> (i8)` | 第 4 节 `parse_float` 接受的写法时为 1 |
| `@native.text_float_of` | `(ptr, ptr) -> (f64)` | 把 `float_ok` 接受的写法转成最近的 `F64` |
| `@native.time_now_ns` | `(ptr) -> (i64)` | 系统时钟，从 1970-01-01 00:00:00 UTC 起的纳秒数。只用于 `xir 0.1` |
| `@native.time_mono_ns` | `(ptr) -> (i64)` | 单调时钟的纳秒数，不往回走。只用于 `xir 0.1` |
| `@native.text_decode_lossy` | `(ptr, ptr, ptr) -> ()` | 结果槽、`Bytes`：按 UTF-8 解码成 `String`，每一段不合法的字节换成一个 U+FFFD（N1） |
| `@native.text_utf8_ok` | `(ptr, ptr) -> (i8)` | `Bytes` 是合法的 UTF-8 时为 1（N1） |

## 3　`std.math`

| 声明 | 说明 |
|---|---|
| `pi: F64`、`e: F64` | 常量 π、e |
| `sqrt(x: F64) -> F64` | 平方根 |
| `pow(base: F64, power: F64) -> F64` | 乘方 |
| `exp(x: F64) -> F64`、`ln(x: F64) -> F64`、`log10(x: F64) -> F64` | 指数、自然对数、常用对数 |
| `sin`、`cos`、`tan`（`x: F64`，弧度）`-> F64`；`atan2(y: F64, x: F64) -> F64` | 三角函数 |
| `abs(x: F64) -> F64` | 绝对值 |
| `min[T: Order](a: T, b: T) -> T`、`max[T: Order](a: T, b: T) -> T` | 较小、较大的一个；相等时是 `a` |
| `clamp[T: Order](x: T, lo: T, hi: T) -> T` | 限制在 `lo` 到 `hi` 之间；`lo` 大于 `hi` 时断线 |

参数有两个及以上时调用要写名字（grammar.md 6.5）：`math.pow(base: 2.0, power: 10.0)`、`math.max(a: x, b: 0)`。

## 4　`std.text`

`String` 自带的方法（`split`、`contains`、`trim` 等）见 types.md 附录 A，这里是补充的函数。位置按字节算的写明"字节"，按字符算的写明"字符"（字符是 Unicode 标量值）。

| 声明 | 说明 |
|---|---|
| `choice NumErr { empty, invalid, out_of_range }` | 解析数字失败的原因 |
| `join(parts: List[String], sep: String) -> String` | 用 `sep` 连起来 |
| `repeat(s: String, times: I64) -> String` | 重复；`times` 不是正数时是空串 |
| `replace(s: String, old: String, new: String) -> String` | 全部替换；`old` 是空串时原样返回 |
| `find(s: String, part: String) -> Option[I64]` | 第一次出现的字节偏移；`part` 是空串时是 `some(0)` |
| `lines(s: String) -> List[String]` | 按 `\n` 或 `\r\n` 切开；末尾的换行不多出空行；空串没有行 |
| `slice(s: String, start: I64, end: I64) -> String` | 第 `start` 到 `end`（不含）个字符；超出范围的部分忽略 |
| `from_chars(chars: List[Char]) -> String` | 把字符连成字符串 |
| `code(c: Char) -> U32` | 码点 |
| `from_code(n: U32) -> Option[Char]` | 码点对应的字符；不是 Unicode 标量值时是 `none` |
| `parse_int(s: String) -> Result[I64, NumErr]` | 十进制整数，开头可以有一个 `+` 或 `-`，不能有空白、`_`；空串 `empty`，写法不对 `invalid`，超出 `I64` `out_of_range` |
| `decode(b: Bytes) -> Option[String]` | 按 UTF-8 解码；不合法时是 `none` |
| `decode_lossy(b: Bytes) -> String` | 按 UTF-8 解码，每一段不合法的字节换成一个 U+FFFD |
| `parse_float(s: String) -> Result[F64, NumErr]` | `[+-]` 加上 `数字+ [. 数字+] [(e\|E) [+-] 数字+]`，或者 `inf`、`+inf`、`-inf`、`nan`（只认小写；`+nan`、`-nan` 不接受）；太大的数是正负无穷，不算错误 |

## 5　`std.collections`

`List`、`Map` 自带的方法见 types.md 附录 A，这里是补充的类型和函数。

| 声明 | 说明 |
|---|---|
| `record Pair[A, B] { left: A, right: B }` | 一对值 |
| `pair[A, B](left: A, right: B) -> Pair[A, B]` | 组成一对 |
| `range(start: I64, end: I64) -> List[I64]` | `start` 到 `end`（不含）的整数 |
| `sum(xs: List[I64]) -> I64` | 和；溢出时断线 |
| `zip[A, B](left: List[A], right: List[B]) -> List[Pair[A, B]]` | 按位置配对，长度取较短的 |
| `concat[T](a: List[T], b: List[T]) -> List[T]` | 接起来 |

## 6　`std.time`

读时钟是普通调用，不是效应（network.md 的规则：读外界不用 `fire`）。

| 声明 | 说明 |
|---|---|
| `record Instant { unix_ns: I64 }` | 时刻：从 1970-01-01 00:00:00 UTC 起的纳秒数 |
| `now() -> Instant` | 现在（系统时钟，可能被调整、往回走） |
| `since(t: Instant) -> Duration` | 从 `t` 到现在过了多久（按系统时钟） |
| `unix_ms(t: Instant) -> I64` | 毫秒数，向零取整 |
| `monotonic() -> Duration` | 单调时钟的读数，只用来量间隔 |
| `from_ns(ns: I64) -> Duration`、`to_ns(d: Duration) -> I64` | 纳秒数与时长互换 |

量间隔：

```x
const t0 = time.monotonic()
work()
log("用了 \{time.monotonic() - t0}")
```

## 7　`std.net` 与 `std.testing`

- `std.net`：HTTP 的出站接口 `Http@1`、入站接口 `Handler@1`，以及 `Request`、`Response`、`NetErr` 等类型，见 [net.md](net.md) 第 2 节。`Http` 由宿主提供，没有原生函数。
- `std.testing`：只能在测试文件里用，见 [testing.md](testing.md) 第 4 节。

## 8　`std.upgrade`

线换掉自己时用到的类型和查询，规则见 [types.md](types.md) 8.6。写了 `reweave { replace self with ... }` 的文件会自动读入这个模块；要用到下面的名字时照常写 `use std.upgrade`。

| 声明 | 说明 |
|---|---|
| `choice Refused` | 请求没有登记成功的原因 |
| `Refused.denied` | 宿主没有放行，或者路径不在放行的目录里 |
| `Refused.missing` | 文件不存在，或者读不出来 |
| `Refused.bad_image(reason: String)` | 不是可用的镜像，ABI 版本不支持，或者不是同一根线 |
| `Refused.conflict(reason: String)` | 装配检查不通过，或者 `keep` 的结构变了又没有对应的 `migrate` |
| `Refused.busy` | 已经有一个请求在等 |
| `last_failure() -> Option[String]` | 最近一次换自己失败的原因：登记成功了，真正换的时候失败，宿主已经退回旧版本。下一次请求登记成功以后清掉 |

原生函数 `request`、`failure` 由降级直接写成 `host.reweave`、`host.reweave_error`（xir.md 7.6），没有原生实现。
