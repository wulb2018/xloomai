# X 的标准库

版本：v0.1 草案（2026-12-20，排期 T3；2026-12-21 时钟改由宿主提供，见第 2 节；同日增加 `std.text` 的 `decode`、`decode_lossy` 和第 7 节 `std.net`，排期 N1；2026-12-22 增加第 8 节 `std.upgrade`，排期 I2；同日增加第 9 节 `std.json`、第 10 节 `std.project`；2026-12-23 增加第 11 节 `std.fs`、`std.process`，排期 T5；同日增加第 12–16 节 `std.date`、`std.random`、`std.encode`、`std.hash`、`std.csv`，补充 `std.math`、`std.text`，排期 T6）。

2026-12-25 增加第 17 节 `std.io` 的内存游标和有界缓冲、第 18 节 `std.system` 的结构化错误，排期 OS1。

本文规定标准库怎样写成、怎样检查和编译（第 1、2 节），以及已经写成的模块（第 3–18 节）。每个函数的完整说明以 `std/x/` 下源码里的文档注释为准，本文列出签名和要点。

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

`native` 是上下文词（grammar.md 2.4），只在 `fn` 前面有这个意思。原生函数只能写在标准库里，不能有泛型参数（`std.json` 的例外，见第 9 节），不能写 `uses`，否则报 `X0164`；写了函数体报 `X0020`。原生函数由标准库的原生部分实现（第 2 节）。

已经写成的模块：`std.math`（第 3 节）、`std.text`（第 4 节）、`std.collections`（第 5 节）、`std.time`（第 6 节）、`std.net` 与 `std.testing`（第 7 节）、`std.upgrade`（第 8 节）、`std.json`（第 9 节）、`std.project`（第 10 节）、`std.fs` 与 `std.process`（第 11 节）、`std.date`（第 12 节）、`std.random`（第 13 节）、`std.encode`（第 14 节）、`std.hash`（第 15 节）、`std.csv`（第 16 节）。

第 17 节的 `std.io` 提供内存游标和有界缓冲。第 18 节的 `std.system` 提供系统错误值、旧错误转换和带结构化错误的文件夹依赖。文件、网络和进程仍由各自的依赖提供。

## 2　编译

- 标准库里用 X 写的函数和别的模块的函数一样：用到哪个，降级时就把它（以及它调用的函数，泛型函数按实际类型）复制进单元（xir.md 第 1 节）。
- 调用原生函数时，降级生成对 `extern func @native.模块_函数` 的调用，例如 `math.sqrt` 是 `@native.math_sqrt`，`time` 模块的私有函数 `now_ns` 是 `@native.time_now_ns`。由标准库的原生部分（`std/native`，Codex）提供。调用约定（不含隐含的 `host`，xir.md 8.1）：

  1. 第一个参数是 `owner: ptr`：结果里有字符串、列表等堆上的内容时，分配在它名下。结果是一个数或真假的函数不看这个参数，v0.2 里传 `null`；
  2. 结果在内存里（xir.md 第 3 节，不是标量）时，接着是结果槽的地址，函数把结果写进去，不返回值；结果是标量时直接返回；
  3. 然后按顺序是各个参数：标量传值，内存里的值（`String` 等）传地址，大小为 0 的不传。

  例如 `float_ok(s: String) -> Bool` 是 `extern func @native.text_float_ok(ptr, ptr) -> (i8)`。

- 只换个类型、机器表示不变的几个原生函数由降级直接生成，没有 `extern`：`time.from_ns`、`time.to_ns`（`I64` 与 `Duration` 都是 `i64`），`math.to_bits`、`math.from_bits`（`bitcast`），`text.code` 和 `text` 的私有函数 `char_of`（`Char` 与 `U32` 都是 `i32`）。
- `text` 的私有函数 `concat`（`join` 用它）降级成固定的辅助函数 `@x.rt.str_join`，先算好总长再一次写好。`repeat`、`slice`、`from_chars` 都通过 `join` 拼接，时间和结果的长度成正比。
- `std.json` 的原生函数都由降级按实际的类型生成，没有 `extern`（第 9.4 节）。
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
| `@native.date_offset_at` | `(ptr, i64) -> (i64)` | 从 1970-01-01 00:00:00 UTC 起的秒数：那时本机的时间比 UTC 早多少秒。问不到时是 0；`x test` 的测试宿主总是给 0（T6） |
| `@native.random_system_seed` | `(ptr) -> (i64)` | 系统给的随机的 64 位，每次不同；`x test` 的测试宿主总是给 1（T6） |
| `@native.hash_sha256` | `(ptr, ptr, ptr) -> ()` | 结果槽、`Bytes`：SHA-256，结果是 32 个字节的 `Bytes`（T6） |
| `@native.hash_hmac_sha256` | `(ptr, ptr, ptr, ptr) -> ()` | 结果槽、密钥、内容：HMAC-SHA-256（T6） |
| `@native.text_is_letter`、`text_is_digit`、`text_is_space`、`text_is_upper`、`text_is_lower` | `(ptr, i32) -> (i8)` | 第 4 节的字符类别（F30） |
| `@native.text_graphemes` | `(ptr, ptr) -> (ptr)` | 按扩展字形簇切开，结果是 `List[String]`（F30） |
| `@native.text_normalize` | `(ptr, ptr, ptr, i64) -> ()` | 结果槽、`String`、形式：0 到 3 依次是 NFC、NFD、NFKC、NFKD，别的断线（F30） |

从 `date_offset_at` 起的都只用于 `xir 0.2`。

## 3　`std.math`

| 声明 | 说明 |
|---|---|
| `pi: F64`、`e: F64` | 常量 π、e |
| `sqrt(x: F64) -> F64` | 平方根 |
| `pow(base: F64, power: F64) -> F64` | 乘方 |
| `exp(x: F64) -> F64`、`ln(x: F64) -> F64`、`log10(x: F64) -> F64` | 指数、自然对数、常用对数 |
| `sin`、`cos`、`tan`（`x: F64`，弧度）`-> F64`；`atan2(y: F64, x: F64) -> F64` | 三角函数 |
| `abs(x: F64) -> F64` | 绝对值 |
| `is_nan(x: F64) -> Bool`、`is_infinite(x: F64) -> Bool` | 是不是 `nan`；是不是正负无穷 |
| `to_bits(x: F64) -> U64`、`from_bits(bits: U64) -> F64` | 小数和它在内存里的 64 位（IEEE 754）互换 |
| `min_i8` `max_i8` `max_u8` …… `min_i64` `max_i64` `max_u64` | 每种整数最小、最大的值，类型就是那种整数（无符号的最小是 0，没有常量） |
| `min[T: Order](a: T, b: T) -> T`、`max[T: Order](a: T, b: T) -> T` | 较小、较大的一个；相等时是 `a` |
| `clamp[T: Order](x: T, lo: T, hi: T) -> T` | 限制在 `lo` 到 `hi` 之间；`lo` 大于 `hi` 时断线 |
| `round_to(x: F64, digits: I64) -> F64` | 四舍五入到小数点后 `digits` 位；0 是取整，负数是取整到十位、百位…… |
| `floor_to`、`ceil_to`、`trunc_to`（`x: F64, digits: I64`）`-> F64` | 往小取、往大取、去掉后面的部分 |

这四个的结果还是小数，按 `x` 写进插值的样子（最短的十进制写法）取整，所以 `round_to(x: 1.005, digits: 2)` 是 `1.01`，不受二进制误差影响；`nan`、`inf` 原样返回。小数换成整数用预置的 `round`、`floor`、`ceil`、`trunc`，放不下时返回 `err(RangeErr)`（types.md 第 4 节）。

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
| `rfind(s: String, part: String) -> Option[I64]` | 最后一次出现的字节偏移；`part` 是空串时是 `s` 的长度 |
| `split_once(s: String, sep: String) -> Option[Pair[String, String]]` | 在第一个 `sep` 处切成 `left`、`right`（`collections.Pair`）；没有 `sep` 时是 `none` |
| `strip_prefix(s: String, prefix: String) -> Option[String]`、`strip_suffix(s: String, suffix: String)` | 去掉开头、末尾的一段；不是以它开头、结尾时是 `none` |
| `words(s: String) -> List[String]` | 按空白切开，不留空的 |
| `wrap_lines(s: String, width: I64) -> List[String]` | 按空白分成词，排成每行最多 `width` 个字符；比 `width` 长的词自己占一行。原来的换行保留 |
| `title(s: String) -> String` | 每个词第一个字符大写，其余小写 |
| `reverse(s: String) -> String` | 字符倒过来排 |
| `is_letter(c: Char) -> Bool`、`is_digit`、`is_space`、`is_upper`、`is_lower` | 按 Unicode 的总类别：字母是 L 开头的，数字只有 Nd，大写 Lu，小写 Ll。空白看 White_Space，和 `trim` 一样 |
| `graphemes(s: String) -> List[String]` | 按扩展字形簇（UAX #29）切开，接起来和 `s` 一样；空串没有 |
| `nfc(s: String) -> String`、`nfd`、`nfkc`、`nfkd` | 四种 Unicode 规范化（UAX #15） |
| `lines(s: String) -> List[String]` | 按 `\n` 或 `\r\n` 切开；末尾的换行不多出空行；空串没有行 |
| `slice(s: String, start: I64, end: I64) -> String` | 第 `start` 到 `end`（不含）个字符；超出范围的部分忽略 |
| `from_chars(chars: List[Char]) -> String` | 把字符连成字符串 |
| `code(c: Char) -> U32` | 码点 |
| `from_code(n: U32) -> Option[Char]` | 码点对应的字符；不是 Unicode 标量值时是 `none` |
| `parse_int(s: String) -> Result[I64, NumErr]` | 十进制整数，开头可以有一个 `+` 或 `-`，不能有空白、`_`；空串 `empty`，写法不对 `invalid`，超出 `I64` `out_of_range` |
| `to_base(n: I64, base: I64) -> String`、`hex(n: I64) -> String` | 写成 2 到 36 进制，字母小写，负数带 `-`；`hex` 是 16 进制。`base` 不在范围里时断线 |
| `parse_base(s: String, base: I64) -> Result[I64, NumErr]` | 反过来：字母不分大小写，开头可以有 `+` 或 `-`，不带 `0x`；错误和 `parse_int` 一样 |
| `decode(b: Bytes) -> Option[String]` | 按 UTF-8 解码；不合法时是 `none` |
| `decode_lossy(b: Bytes) -> String` | 按 UTF-8 解码，每一段不合法的字节换成一个 U+FFFD |
| `parse_float(s: String) -> Result[F64, NumErr]` | `[+-]` 加上 `数字+ [. 数字+] [(e\|E) [+-] 数字+]`，或者 `inf`、`+inf`、`-inf`、`nan`（只认小写；`+nan`、`-nan` 不接受）；太大的数是正负无穷，不算错误 |
| `fixed(x: F64, digits: I64) -> String` | 按固定的位数写出，规则和 `math.round_to` 一样：`fixed(x: 12.5, digits: 2)` 是 `12.50`。从不用指数写法；结果是 0 时不带负号 |
| `thousands(s: String) -> String` | 给数字的写法加千分位的逗号：`-1234567.5` → `-1,234,567.5`。只看开头的整数部分 |
| `pad_left(s: String, width: I64, fill: Char) -> String`、`pad_right` | 在左边、右边补到 `width` 个字符；已经够长时原样返回 |

## 5　`std.collections`

`List`、`Map` 自带的方法见 types.md 附录 A，这里是补充的类型和函数。

| 声明 | 说明 |
|---|---|
| `record Pair[A, B] { left: A, right: B }` | 一对值 |
| `pair[A, B](left: A, right: B) -> Pair[A, B]` | 组成一对 |
| `record Indexed[T] { index: I64, value: T }` | `List.enumerate()` 得到的一项 |
| `record Entry[K, V] { key: K, value: V }` | `Map.entries()` 得到的一项 |
| `record Partition[T] { matched: List[T], rest: List[T] }` | `List.partition(f)` 的结果 |
| `to_map[K: Hash, V](pairs: List[Pair[K, V]]) -> Map[K, V]` | 把一对对值做成映射，左边是键；键重复时用后面的值 |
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

- `std.net`：HTTP 的出站接口 `Http@1`、入站接口 `Handler@1`、边收边读的 `Live@1`、WebSocket 的 `Socket@1`，以及 `Request`、`Response`、`NetErr`、`EventReader` 等类型，见 [net.md](net.md) 第 2、4–6 节。`Http`、`Live`、`Socket` 由宿主提供，没有原生函数。 Resolver、Tcp、Listener、Udp 和 Server 的接口与授权见 [net.md 第 9 节](net.md)。
- `std.testing`：只能在测试文件里用，见 [testing.md](testing.md) 第 4 节。

## 8　`std.upgrade`

换线、装插件时用到的类型和查询，规则见 [types.md](types.md) 8.6 到 8.8。写了 `reweave` 的文件会自动读入这个模块；要用到下面的名字时照常写 `use std.upgrade`。

| 声明 | 说明 |
|---|---|
| `choice Refused` | 没有换成、没有装上、没有拆掉的原因。换自己时只会得到前五种，表示请求没有登记成功 |
| `Refused.denied` | 宿主没有放行，或者路径不在放行的目录里 |
| `Refused.missing` | 文件不存在，或者读不出来 |
| `Refused.bad_image(reason: String)` | 不是可用的镜像，ABI 版本不支持，或者不是同一根线 |
| `Refused.conflict(reason: String)` | 装配检查不通过，或者 `keep` 的结构变了又没有对应的 `migrate`；换别的线、装拆插件时还有 types.md 8.7、8.8 列出的几种 |
| `Refused.busy` | 已经有一个请求在等 |
| `Refused.failed(reason: String)` | 做了，但新的线没起来，已经退回原来的样子。换自己时没有 |
| `Refused.rejected` | 新的线要的权限变多，没有得到同意。换自己时没有 |
| `last_failure() -> Option[String]` | 最近一次换自己失败的原因：登记成功了，真正换的时候失败，宿主已经退回旧版本。下一次请求登记成功以后清掉 |
| `inserted() -> List[String]` | 这根线用 `insert` 装上、现在还在的线的全名，先装的在前。断线的、停下等依赖的也算；`x test` 里总是空的 |

原生函数 `request`、`failure` 由降级直接写成 `host.reweave`、`host.reweave_error`（xir.md 7.6），没有原生实现。`inserted` 写成 `host.inserted`。换别的线由降级写成 `host.replace`（xir.md 7.7），装拆插件写成 `host.plug`（xir.md 7.8），再用私有函数 `outcome` 把结果换成 `Result`。

## 9　`std.json`

JSON 的解析、生成，以及**直接解码成自己的类型**。编码规则和工具的参数、结果用同一张表（[agent.md](agent.md) 第 2 节），所以同一个类型给模型看的、存进文件的、发到网上的是同一种写法。

```x
/// 服务的配置。
pub record Config {
    host: String len 1..=255
    port: U16 in 1..=65535
    tags: List[String]
    note: Option[String]
}

pub fn load(text: String) -> Result[Config, json.JsonErr] {
    return json.decode(text)
}
```

`load("{\"host\":\"a\",\"port\":0,\"tags\":[]}")` 的结果是 `err(out_of_range("$.port", "1..=65535"))`。

### 9.1　声明

| 声明 | 说明 |
|---|---|
| `decode[T: Json](text: String) -> Result[T, JsonErr]` | 解码成 `T`。`T` 里没有的字段忽略 |
| `decode_strict[T: Json](text: String) -> Result[T, JsonErr]` | 同上，但是有多余的字段时报 `unknown` |
| `encode[T: Json](value: T) -> String` | 编码成紧凑的 JSON |
| `pretty[T: Json](value: T) -> String` | 编码成给人看的 JSON：每项一行，缩进两格 |
| `parse(text: String) -> Result[Value, JsonErr]` | 解析任意的 JSON，等于 `decode[Value]` |
| `get[T: Json](value: Value, path: String) -> Result[T, JsonErr]` | 取出一处，换成 `T`。没有这一项时：`T` 是 `Option` 就是 `none`，否则 `missing` |
| `to_value[T: Json](value: T) -> Value`、`from_value[T: Json](value: Value) -> Result[T, JsonErr]` | 和 `Value` 互换 |
| `choice Value` | 任意的 JSON：`null`、`bool`、`int(I64)`、`float(F64)`、`big(String)`、`string`、`list`、`object` |
| `choice JsonErr` | 失败的原因，见 9.3 |

解码记录时，`decode` 和 `decode_strict` 按声明顺序补缺失字段的默认值。没有默认值的 `Option` 字段取 `none`，其余缺失字段报 `missing`。明写 `null` 不算缺失。工具参数仍按宿主原有规则检查。

事先知道结构时直接用 `decode`，不需要 `Value`。`T` 由期望的类型决定，或者写出来：`json.decode[Config](text)`；都没有时报 `X0323`。

`Value.big` 是 `I64`、`F64` 都放不下的数（`18446744073709551615`、`1e999`），保留原来的写法，再编码时原样写出。`Value` 编码成它表示的 JSON 本身，不写分支名。`object` 保持键的先后顺序。

### 9.2　约束 `Json`

包含自己的记录和选择也可以编码。检查一圈回到同一个类型时，只需继续检查其余字段。

泛型参数写 `[T: Json]`，要求实际的类型能编码成 JSON：agent.md 第 2 节说的能编码的类型，加上 `Value`。不满足时报 `X0360`，提示里说明是哪一部分编码不了。`Option[Value]` 不能编码，因为 `Value` 本身可以是 `null`。有 `private` 字段的记录也没有 `Json`。

`Value` 目前**不能**用在工具的参数和结果里（报 `X0409`）：宿主按类型表编码，还不认识它。要收任意的 JSON 时，参数写 `String`，在工具里用 `json.parse`。

### 9.3　解码的规则

和工具参数的规则一样（字段、分支怎么写，`Option` 的字段可以不写，整数不能写成 `3.0` 或 `1e3`，不能有重复的键），另外规定：

1. **限制一起检查**：记录字段、选择分支的字段、区分类型的底层类型上写的 `in`、`len`（包括里面各层的泛型参数上的）。不满足时报 `out_of_range`，不断线。写在 `const` 的类型上的限制不归 `decode` 检查。
2. **多余的字段**：`decode` 忽略，别人的格式以后加了字段也不会坏；`decode_strict` 报错。被忽略的部分仍然要是合法的 JSON。
3. **小数**可以写成 `encode` 写出的 `"NaN"`、`"Infinity"`、`"-Infinity"`。超出 `F64`（`F32`）范围的数报 `out_of_range`，不悄悄变成无穷。
4. **时长**可以是负的（`"-2h"`）。时长 0 写成 `"0s"`。
5. 数组和对象最多嵌套 128 层，再深报 `syntax`。
6. 文本要是严格的 JSON（RFC 8259）：没有注释，最后一项后面没有逗号，字符串里的控制字符要转义，`\uD800`–`\uDFFF` 要成对。值的前后可以有空白，后面不能有别的内容。

从左到右读，报告遇到的**第一个**错误：

| 分支 | 含义 |
|---|---|
| `syntax(line: I64, column: I64, reason: String)` | 不是合法的 JSON。行、列从 1 数起，列按字符数 |
| `missing(path: String)` | 缺少字段。读完整个对象以后才知道，所以排在这个对象里别的错误后面 |
| `unknown(path: String)` | 多余的字段（`decode_strict`） |
| `duplicate(path: String)` | 同一个键写了两次 |
| `wrong_type(path: String, want: String, got: String)` | 类型不对：`want` 是要的，`got` 是实际的 |
| `out_of_range(path: String, want: String)` | 类型对，值或长度不在 `want` 的范围里 |

`path` 从 `$`（最外层）写起：`.名字`、`[序号]`，键里有字母、数字、`_` 和 ASCII 以外的字符时直接写，有别的字符时写成 `["a b"]`，例如 `$.users[2]["first name"]`。`get` 的 `path` 是同一种写法；写错时总是报 `syntax`（行是 1，列是路径里的位置），不管值里有没有前面那几项。

`want`、`got`、`reason` 是给人和模型看的说明，文字以后可能改，程序不要拿它们比较。

### 9.4　编译

`decode`、`decode_strict`、`encode` 是带泛型参数的原生函数（只有 `std.json` 可以这样写），由降级按实际的类型生成辅助函数：`@x.jdec.类型编码`（类型的写法里带限制时后面加 `.l编号`）和 `@x.jenc.类型编码`。解码直接写进值的内存，不经过中间的 `Value`；认字和报错调用 `std/x/json.x` 里 `Cursor` 的方法。后端和宿主都不用为它做什么。

## 10　`std.project`

读写、检查、测试、编译一个 X 项目：接口 `Project@1` 和它用到的类型，见 [project.md](project.md)。`Project` 由宿主提供，没有原生函数。

## 11　`std.fs` 与 `std.process`

读写用户放行的文件夹、运行用户放行的程序：接口 `fs.Folder@1`、`process.Program@1` 和它们用到的类型，见 [fs.md](fs.md)。都由宿主提供，没有原生函数。

## 12　`std.date`

日期、星期和时区。时刻是 `time.Instant`，`date.DateTime` 是墙上的钟看到的年月日时分秒，两者靠时区互相换。

```x
use std.date
use std.time

/// 给用户看的时间，例如“12月23日 09:05”。
pub fn shown(t: time.Instant) -> String {
    return date.from_instant(t: t, zone: date.Zone.local).format("M月D日 HH:mm")
}

/// 离截止日期还有几天。
pub fn days_left(deadline: String) -> Result[I64, date.DateErr] {
    return ok(date.now(date.Zone.local).days_until(date.parse(deadline)?))
}
```

### 12.1　声明

| 声明 | 说明 |
|---|---|
| `choice Zone { local, utc, fixed(minutes: I64 in -1439..=1439) }` | 时区。`local` 是这台电脑的；`fixed` 是比 UTC 早多少分钟，北京时间是 480 |
| `record DateTime` | 字段 `year`、`month`、`day`、`hour`、`minute`、`second`、`ns`，除 `year` 以外都有范围限制 |
| `choice DateErr { syntax(column: I64, reason: String), not_real, out_of_range }` | 写法不对；没有这一天或这个时刻；超出 `Instant` 的范围 |
| `of(year: I64, month: I64, day: I64) -> Option[DateTime]` | 这一天的 0 点；没有这一天时是 `none` |
| `now(zone: Zone) -> DateTime`、`from_instant(t: time.Instant, zone: Zone) -> DateTime` | 现在、一个时刻在 `zone` 的日期和时间 |
| `days_in_month(year: I64, month: I64) -> I64` | 这个月有几天 |
| `parse(s: String) -> Result[DateTime, DateErr]` | 读 `2026-12-23`、`2026-12-23 09:05`、`2026-12-23T09:05:30.25`；带时区的报 `syntax` |
| `parse_as(s: String, pattern: String) -> Result[DateTime, DateErr]` | 按格式读。没有写到的部分：年是 2000，月、日是 1，时分秒是 0 |
| `parse_instant(s: String, zone: Zone) -> Result[time.Instant, DateErr]` | 读 ISO 8601 的时刻；没有写时区的按 `zone` 算 |
| `iso(t: time.Instant, zone: Zone) -> String` | 按 ISO 8601 写出：`2026-12-23T09:05:00+08:00`，UTC 写成 `Z` |

`DateTime` 的方法：

| 方法 | 说明 |
|---|---|
| `format(pattern: String) -> String` | 按格式写出 |
| `at(hour: I64, minute: I64, second: I64) -> Option[DateTime]` | 同一天的另一个时刻 |
| `weekday() -> I64` | 1 是星期一，7 是星期日 |
| `add_days(days: I64)`、`add_months(months: I64)`、`add(by: Duration)` `-> DateTime` | 往后数，负数是往前。加月时，那个月没有这一天就取最后一天 |
| `days_until(other: DateTime) -> I64` | 到 `other` 那天还有几天，不看时分秒 |
| `is_before(other: DateTime) -> Bool` | 是不是更早 |
| `to_instant(zone: Zone) -> Option[time.Instant]` | 在 `zone` 是哪个时刻；超出 `Instant` 的范围（大约 1677 年到 2262 年）时是 `none` |

### 12.2　格式

| 写法 | 含义 |
|---|---|
| `YYYY`、`YY` | 四位的年、年的后两位（读入时是 2000 年以后） |
| `MM` `DD` `HH` `mm` `ss` | 两位的月、日、时（24 小时）、分、秒，不够两位补零；读入时正好两位 |
| `M` `D` `H` `m` `s` | 同上，不补零；读入时一位或两位 |
| `SSS` | 毫秒，三位 |
| `[文字]` | 原样的文字，里面可以有字母 |

`T`、标点、空格、汉字原样写出。别的英文字母（例如 `yyyy`、`hh`）是程序写错了，断线并说明能用哪些。格式要写成固定的文字，不要用用户输入的内容。

### 12.3　时区

- `local` 的规则由系统给，夏令时也算进去。每次都问系统，用户改了时区，下一次就用新的。很多年以前的规则，Windows 知道的比 Linux 少，结果可能不同。
- 夏令时开始时跳过去的那一段（例如 2:00 到 3:00 之间），`to_instant` 往后推一样长；结束时重复的那一段，取前一次。
- `add_days`、`add_months`、`add` 只算日历，不管夏令时。要量真正过了多久，用 `Instant` 的 `unix_ns` 相减。
- **测试里 `local` 固定是 UTC**，时钟从 2000-01-01 开始，每次结果一样。要测别的时区，把 `Zone` 做成参数，传 `fixed`。
- 没有时区的名字（`Asia/Shanghai`），也没有闰秒：第 60 秒是 `not_real`。

## 13　`std.random`

随机数。生成器是一个值，里面是现在的状态；同一个种子得到同一串数，Windows 和 Linux 一样，以后的版本也不变。

```x
use std.random

/// 抽一张牌，再掷两次骰子。
pub fn play(cards: List[String]) -> String {
    var r = random.seeded(random.system_seed())
    const card = r.pick(cards).unwrap_or("没有牌")
    const total = r.int(lo: 1, hi: 6) + r.int(lo: 1, hi: 6)
    return "\{card} \{total}"
}
```

| 声明 | 说明 |
|---|---|
| `record Random` | 生成器。字段是内部状态，可以存进 `keep`，不要自己改 |
| `seeded(seed: I64) -> Random` | 用种子建生成器。不同的种子得到不同的状态，相邻的种子得到的数没有关系 |
| `system_seed() -> I64` | 从系统取一个种子，每次不同；**测试里总是 1** |
| `Random.int(lo: I64, hi: I64) -> I64` [var] | 从 `lo` 到 `hi`，两头都算，机会均等；`lo` 大于 `hi` 时断线 |
| `Random.float() -> F64` [var] | 0 到 1，可以是 0，不会是 1；53 位 |
| `Random.pick[T](xs: List[T]) -> Option[T]` [var] | 随机取一项，空列表是 `none` |
| `Random.shuffle[T](xs: List[T]) -> List[T]` [var] | 打乱以后的新列表，每种顺序机会均等 |

- **要能重现的地方**（测试、关卡、存档），把种子做成参数或者存下来，用 `seeded`。只在程序最外面用 `system_seed`。
- 算法是 MRG32k3a（P. L'Ecuyer，1999），周期约 2^191。`seeded` 怎样把种子变成状态，见源码。
- **不能用来做密码、令牌、密钥**：看到几个输出就能算出后面的。

## 14　`std.encode`

字节和文字互相转换。编码不会失败；解码不认得时是 `none`。文字先用 `s.bytes()` 换成字节，字节用 `text.decode` 换回文字。

| 声明 | 说明 |
|---|---|
| `base64(b: Bytes) -> String` | 标准字母表，末尾用 `=` 补齐 |
| `base64_url(b: Bytes) -> String` | 网址和文件名能用的字母表（`-`、`_`），不补 `=` |
| `from_base64(s: String) -> Option[Bytes]` | 两种字母表都认，末尾的 `=` 可以不写，写了就要正确；有空格、换行，或者多出来的位不是 0 时是 `none` |
| `hex(b: Bytes) -> String`、`from_hex(s: String) -> Option[Bytes]` | 十六进制，每个字节两位。写出是小写，读入大小写都认，不认 `0x` |
| `percent(s: String) -> String` | 网址里一个部分的写法：字母、数字、`-` `.` `_` `~` 以外的每个字节写成 `%` 加两位大写十六进制（RFC 3986） |
| `from_percent(s: String) -> Option[String]` | 读 `%` 写法。`%` 后面不是两位十六进制，或者结果不是合法的 UTF-8 时是 `none`。`+` 原样保留 |

`percent` 用在查询参数的名字、值和一段路径上，不用在整个网址上，否则 `/`、`?` 也会被换掉：

```x
use std.encode

/// 搜索的网址。
pub fn search_url(words: String) -> String {
    return "https://example.com/search?q=\{encode.percent(words)}"
}
```

## 15　`std.hash`

| 声明 | 说明 |
|---|---|
| `sha256(b: Bytes) -> Bytes` | SHA-256 摘要，32 个字节 |
| `hmac_sha256(key: Bytes, message: Bytes) -> Bytes` | 用密钥算的 HMAC-SHA-256（RFC 2104），32 个字节 |

要文字时用 `encode.hex` 或 `encode.base64`：

```x
use std.encode
use std.hash

/// 内容的摘要，用来判断两份内容是不是一样。
pub fn digest(body: String) -> String {
    return encode.hex(hash.sha256(body.bytes()))
}

/// 请求的签名。
pub fn sign(secret: String, body: String) -> String {
    return encode.hex(hash.hmac_sha256(key: secret.bytes(), message: body.bytes()))
}
```

一次最多算 256 MiB。**不要用 SHA-256 存用户的密码**，它太快，容易被一个个试出来。大模型的 key 由宿主保管（[net.md](net.md)），不要当作 `secret` 写进程序。

## 16　`std.csv`

逗号分隔的表格，规则是 RFC 4180。

| 声明 | 说明 |
|---|---|
| `parse(s: String) -> Result[List[List[String]], CsvErr]` | 一行一行读，每行的格数可以不同 |
| `parse_table(s: String) -> Result[List[Map[String, String]], CsvErr]` | 第一行是表头，后面每行是一个“列名 → 文字”的 `Map`，顺序和表头一样 |
| `write(rows: List[List[String]]) -> String` | 写出，每行末尾是 `\n` |
| `write_table(columns: List[String], rows: List[Map[String, String]]) -> String` | 写出表头和每一行；行里没有的列写成空的，多出来的键不写 |
| `choice CsvErr { syntax(line: I64, reason: String), columns(line: I64, want: I64, got: I64), same_name(name: String) }` | 引号没有结束，或者结束以后还有别的字；格数和表头不一样；表头里有两列同名。行号从 1 数 |

- 一格以引号开头时，到结束的引号为止都是它的内容，可以有逗号和换行，两个引号是一个引号字符。引号不在开头时当作普通的字。空格是内容的一部分，不去掉。
- `\n`、`\r\n`、`\r` 都是换行。空行跳过；最后一行的换行可以没有；开头的 BOM（U+FEFF）去掉。
- 写出时，有逗号、引号、换行的格加引号。读回来和原来一样，只有一格都没有的行例外：它写成空行，读的时候跳过。
- 都是文字，要数字用 `text.parse_int`、`text.parse_float`。
- 用 Excel 打开有汉字的文件时，开头要有 BOM，否则是乱码：`"\u{FEFF}\{csv.write(rows)}"`。

```x
use std.csv
use std.text

/// 某一列的合计，不是数的格不算。
pub fn total(file: String, column: String) -> Result[F64, csv.CsvErr] {
    var sum = 0.0
    for row in csv.parse_table(file)? {
        set sum = sum + text.parse_float(row.get(column).unwrap_or("")).unwrap_or(0.0)
    }
    return ok(sum)
}
```

## 17　`std.io`

[源码](../std/x/io.x) · [从十六进制中取一段](examples/byte_reader.x)

### 17.1　内存游标

`cursor(data: Bytes) -> Cursor` 为已有字节建立只读游标。`Cursor.data` 是原字节，`Cursor.position` 是下一次读取的字节位置，从 0 开始，类型为 `I64`。游标按值复制，复制后的位置互不影响。方法会改变接收者，需使用 `var`。所有失败都保留调用前的位置。

| 方法 | 行为 |
| --- | --- |
| `read(len: I64) -> Result[Bytes, IoErr]` | 取剩余数据和 `len` 中较小的字节数，按实际读取量前进。已在末尾或超过末尾时返回空字节，不移动 |
| `read_exact(len: I64) -> Result[Bytes, IoErr]` | 必须读满。剩余不足时返回 `unexpected_eof(needed: I64, available: I64)`，不会消耗剩余数据 |
| `seek(origin: SeekFrom) -> Result[I64, IoErr]` | 返回新位置。`start(position: I64)` 从开头计，`current(offset: I64)` 从当前位置计，`end(offset: I64)` 从数据长度计。偏移以字节为单位 |

两个读取方法先检查长度，负数返回 `invalid_length`。当前位置为负数时读取或相对当前位置定位返回 `invalid_position`。合法位置为 0 到 `I64` 最大值，包括末尾以外的位置。定位的数学结果超出范围时返回 `invalid_position`，计算不得回绕。合法位置上读 0 个字节总是成功。游标不打开系统资源，不引入等待点，也不改变文件或网络权限。

### 17.2　有界字节缓冲

[分块读取文本行和二进制报文](examples/byte_stream.x)

`buffer(capacity: I64) -> Result[Buffer, BufferErr]` 建立一个先进先出的内存缓冲。容量为正，否则返回 `invalid_capacity`。容量按字节计，限制缓冲中尚未读走的数据。创建时不按容量分配。读写都是同步的纯内存操作，不打开资源、不产生等待点、不向其它线共享可写内存。调用方负责在可继续时重试。

以 `var` 保存缓冲。`capacity` 为总容量，`size` 为未读字节数，`finished` 表示输入是否结束。用方法维护记录，勿自行修改字段。`storage`、`head`、`delimiter` 和 `scanned` 只用于存储和增量查找，可能含已读数据，不要把整份记录当作可发送的数据或日志。复制缓冲得到独立的值。能检测到的非法布局返回 `invalid_state`，不得依靠这个检查认证外部数据。

| 方法 | 结果 | 约定 |
| --- | --- | --- |
| `write(data: Bytes)` | `Result[I64, BufferErr]` | 写入可容纳的前缀，返回实际数量。空输入写 0。满时写非空输入返回 `would_block`，调用方保留未写部分 |
| `write_all(data: Bytes)` | `Result[Unit, BufferErr]` | 超过总容量返回 `too_large`。只是当前空间不足则返回 `would_block`。失败不写入任何字节 |
| `finish()` | `Unit` | 关闭写入端，可重复。此后两种写法即使输入为空也返回 `closed`，原有字节仍可读 |
| `read(len: I64)` | `Result[Option[Bytes], BufferErr]` | 最多取 len 字节。读取 0 字节总是 `some` 空字节。正长度读取暂时无数据时返回 `would_block`，输入结束且读空才返回 `none` |
| `read_exact(len: I64)` | `Result[Bytes, BufferErr]` | 先拒绝超过容量的长度（`too_large`）。不足时输入未结束报 `would_block`，已结束报 `unexpected_eof(needed, available)`。读 0 字节成功 |
| `read_until(delimiter: U8)` | `Result[Option[Bytes], BufferErr]` | 取到首个分隔字节为止，包含该字节。结束时交付无分隔符的非空尾段，再读返回 `none` |
| `read_line()` | `Result[Option[String], BufferErr]` | 按 LF 取一行，去掉末尾的 LF 或 CRLF。单独的 CR 保留。整行到齐或输入结束才校验 UTF-8。空行是 `some("")`，结束且读空才是 `none` |

`read` 和 `read_exact` 的负长度报 `invalid_length`。按分隔符或按行读取时，分隔字节也占容量。未找到分隔符且输入未结束，有空间报 `would_block`，已满报 `too_large`。这时可以改用普通读取，或在确认没有后续输入时调用 `finish` 再取最后一段。所有读取失败都不消费数据，包括 `invalid_utf8`。允许随后通过 `read_until(10)` 取得该行原始字节。已经读出的字节不受后续缓冲复用影响。

## 18　`std.system`

[源码](../std/x/system.x)用 X 写成。`use std.system` 本身不取得系统权限。转换函数只处理值。已有 `fs.Folder@1`、`process.Program@1`、内存游标和缓冲的错误签名、编码及行为保持不变。宿主采集的原始码不会通过这些旧接口传入 X。

### 18.1　`SystemErr`

| 字段 | 类型 | 约定 |
| --- | --- | --- |
| `operation` | `String` | 操作名，例如 `fs.read`。调用者传固定名称，不能用路径、参数或消息代替 |
| `origin` | `Origin` | `os` 系统操作，`policy` 策略，`library` 库，`reconstructed` 从旧码重建，`unknown` 来源无法确定 |
| `kind` | `ErrorKind` | 可移植的原因，用于分支处理。未识别的类别用 `other(name: String)` 携带稳定名称。不能依据展示文本、原始码是否存在来猜测来源 |
| `raw` | `RawCode` | `present(domain: String, code: I64)` 同时保留域和数值，如 `win32`、`errno`。`absent` 表示确认没有原始码，`not_recorded` 表示当时没有记录。数值 0 不代表缺失 |
| `progress` | `Progress` | `not_applicable` 无此计量，`unknown` 无法确认进度，`bytes(requested: Option[I64], completed: Option[I64])` 分别记请求量与完成量。已知数量非负，`none` 和 `some(0)` 含义不同 |
| `outcome_known` | `Bool` | 操作已产生的效果是否确定。知道错误类别不保证知道实际写入量或进程终态 |
| `retry` | `Retry` | `no` 不原样重试，`when_ready` 等输入或空间等条件改变，`unknown` 没有可靠建议。没有分支会发起重试或绕过授权 |

`ErrorKind` 覆盖 `not_found`、`already_exists`、`bad_path`、`wrong_kind`、`permission_denied`、`busy`、`too_large`、`invalid_length`、`invalid_position`、`invalid_capacity`、`invalid_state`、`invalid_utf8`、`unexpected_eof(available: Option[I64])`、`would_block`、`closed`、`broken_pipe`、`timed_out`、`cancelled`、`failed` 和 `other(name: String)`。`failed` 对应旧接口无法细分的失败。编码未知类别时显式使用 `other`，解码器仍按第 9 节处理未声明的选择分支。

这些值可以由普通 X 代码构造，不能当作宿主授权或实际操作的证据。记录和选择按普通值编码，转换不会从旧错误中拷贝路径或原因文本。自填的操作名、域和类别名不会自动清洗。

#### 18.1.1　部分进度和重试

- `Progress.bytes` 只记录本次请求。已完成前缀 k 用 some(k)，确认零用 some(0)，无法观测或超出 I64 用 none。请求量和完成量独立记录。没有任何进度信息用 unknown，非字节操作用 not_applicable。`remaining_bytes()` 只在 0 ≤ k ≤ 已知请求量时返回差值。读到、交给上层、写入临时文件、提交到最终目标和持久化是不同事实，须按具体方法解释。最终提交失败时，即使剩余为零也保留错误。
- 因中断而未交付结果，保留确知的进度，不能推测已经回滚。不能确定效果时 outcome_known 为假。没有更细分类时可用 other("interrupted")，不把取消、断管、超时和中断合并。原始码按本次调用的实际域和来源保留，已被下层处理的中断不伪造为上层失败。
- `SystemErr.wait_for_ready()` 是保守的字节流提示。仅在 busy 或 would_block、when_ready、已知结果、正请求和已知完成零时返回 true。提示仅用于等待条件变化。部分完成、未知效果、取消和断管都不能据此自动重放。无论返回值如何，重新操作仍须自行核对位置、幂等性、时限和授权。
- `ProcessFailure.confirmed_not_started()` 仅在 process.run 的 request、directory 或 launch 阶段，状态 not_started、结果已知且字节量不适用时返回 true。接管失败也可能已经启动。启动后超时即使取得了退出码也不证明无副作用。原始错误和进程终态分开，退出码不冒充系统错误码。对照 [进程记录](../runtime/core/src/program.md)和[文件错误](../runtime/files/README.md)。

### 18.2　转换为 `SystemErr`

| 函数 | 保留的信息 |
| --- | --- |
| `from_fs(operation: String, error: fs.FsErr)` | `missing`、`exists`、`not_text`、`denied` 分别转成 `not_found`、`already_exists`、`invalid_utf8`、`permission_denied`。其余按同名分支。进度未知 |
| `from_process(error: process.ProcessErr)` | 操作名固定为 `process.run`。`denied`、`timeout`、`failed` 分别对应 `permission_denied`、`timed_out`、`failed`。进度不适用。普通非零退出仍由调用者处理 `Output` |
| `from_cursor(operation: String, error: io.IoErr)` | 保留长度、位置或提前结束类别。除精确读提前结束外，进度不适用 |
| `from_buffer(operation: String, error: io.BufferErr)` | 保留各分支。容量无效时进度不适用。其它失败完成量为零，只有提前结束时知道请求量。`would_block` 给出 `when_ready` |

文件和程序的旧错误统一保留 `unknown` 来源、`not_recorded` 原始码、`outcome_known = false` 和 `unknown` 重试建议。即使文字中含有数字，也不能据此恢复系统码、停止原因或退出状态。

内存游标和缓冲的来源为 `library`，原始码为 `absent`，结果确定。除 `would_block` 外均给出 `no`。精确读提前结束时，原有 `needed` 进入请求量，`available` 是失败时还可读取的字节数，完成量为零。该约定只针对第 17 节的两种内存实现。示例见[解析报文头](examples/system_errors.x)。

### 18.3　`Folder@1`

`need files: system.Folder@1` 通过提供方读写放行的目录，成员和错误的对应关系见 [fs.md 第 2.1 节](fs.md)。使用支持该接口的宿主时，文件操作失败可直接返回 `SystemErr`。`from_fs` 仅供使用旧的 `fs.Folder@1` 时转换。两种接口都必须遵守文件夹的路径、效应和授权限制。

`need files: system.Readers@1` 提供对同一次打开的普通文件的访问。`ReaderId` 是编号，`ReadChunk` 是一段字节和末尾标志。获取、定位、读取、关闭和取消规则见 [fs.md 第 2.2 节](fs.md)。

### 18.4　`Program@1`

`need app: system.Program@1` 通过提供方运行放行的程序。`place()` 返回完整路径，`run(call: process.Call)` 使用 `fire` 并返回 `Result[ProcessOutput, ProcessFailure]`。`ProcessOutput` 分开报告 `ExitStatus` 和两路字节及截断标记。`ProcessFailure` 保留 `SystemErr`、`ProcessPhase` 和 `ProcessState`。字段及未知值的含义见 [fs.md 第 5.1 节](fs.md)。旧的 `from_process` 不能恢复终态。

### 18.5　`Events@1`

`need events: system.Events@1` 只处理提供方内的字节消息。每根提供线独立排序，在一次操作内决定结果。普通线不共享可变内存。接口不授予系统权限，也不会启动线程。当前可用的 [FakeEvents](testing.md) 用虚拟时钟，原生事件唤醒、限额归属和撤权排空由 R06 联调。

`ChannelId`、`GroupId`、`WaitId` 为不同的 I64 编号。同一实例从 1 起单调分配，不回绕、不复用。它们只在该提供方内有意义，不能作为身份凭据。不要混用两个提供方的编号，数值可能相同。同一提供方的客户须互信。实例结束后所有编号失效，不能携带旧编号向新实例重放。

1. `channel(capacity)` 为一条 FIFO 分配 1–64 个消息位。发送 `send(id, data)` 每次交付一整条消息，0–4096 字节。满时返回 `would_block`，不覆盖、不截断。成功只表示队列或等待者已接收。`close(id)` 可重复，拒绝后续发送，已有消息仍可取。关闭且队列清空后 `release(id)` 归还通道名额。已分配给任务的结果不受释放影响。
2. `group()` 建立一组等待任务。`select(owner, sources, deadline)` 先验证组开放、绝对截止毫秒非负和 1–16 个有效且互异的通道，再登记一个任务并立即尝试分配。`now_ms()` 只在同一提供方内可比。当前时间大于或等于截止时间即为 `expired`，不消费消息。登记成功会占用一个名额，包括立即结束的任务。
3. 按登记顺序处理待决任务。每组从第 0 个来源开始扫描，选中后下次从该位置的下一项开始，按当次列表长度取模。选中非空队列时移出队首得到 `message(channel, data)`，选中已关闭的空队列得到 `drained(channel)`。空消息仍是消息。其他分支不消费。稳定顺序的就绪来源轮转，调用者可在观察到结束后移除该来源。
4. `take(id)` 在待决时返回 `ok(none)`，无副作用。收到事件后再查，避免忙轮询。终态返回 `ok(some(WaitEnd))` 并归还名额，再取报 `invalid_state`。`cancel(id)` 仅首次从待决转为 `cancelled` 时返回 true。若已决但未取则返回 false，须照常领取。见[立即检查两个来源](examples/choose_message.x)。
5. `stop(owner)` 封组，拒绝新任务，将本组所有待决任务转为 `cancelled`，返回实际取消数。重复停止返回 0。逐个领取结果后调用 `finish(owner)` 归还组名额。没有任务的组也可直接结束。对仍有任务的组执行 finish 返回 `busy`，不改变组。任务组只管理等待，不拥有来源通道。
6. 注入故障、截止、消息、关闭、取消按提供方处理顺序竞争，首个终态不可更改。任务故障为 `WaitEnd.failed(cause)`，保留原始 `SystemErr` 的操作、来源、原始码、进度、确定性和重试建议。调用本身被拒用外层 `err`，操作名为 `events.` 加方法名，来源 library，无原始码，进度不适用，结果已知。禁止据此自动重发消息。

离线实例同时最多 16 条通道、16 个组和 64 个未领取任务。满额或资源未排空为 `busy`，与 `would_block` 一样仅在条件变化后再尝试。容量、来源数、时限不合法分别为 `invalid_capacity`、`invalid_length`、`invalid_position`。未知编号、重复来源为 `invalid_state`。向已关闭通道发送、向已停止组登记为 `closed`。消息超限或编号用尽为 `too_large`。这些拒绝均不分配编号、不消费消息。

## 19　`std.os`

[源码](../std/x/os.x)的 `OsString.linux(Bytes)` 和 `OsString.windows(List[U16])` 显式选择平台，在任一宿主均可处理。Linux 文本用 `s.bytes()`，Windows 用 `os.wide(s)`。两种表示都保留嵌零，`has_zero()` 可在进入零结尾接口前检查并拒绝。严格转换 `strict()` 遇到非法 UTF-8 或未配对的代理项返回 none。`display()` 用替代字符显示，多个原值可显示为同一串。往返传递、比较、路径和授权都不能借道显示文字。

### 19.1　词法路径

`path()` 返回 `Path`。原始前缀 `prefix` 和类型 `kind` 分离。Linux 只有斜线分隔，反斜杠是普通字节。Windows 识别盘符、UNC 共享、设备和逐字前缀，普通路径接受两种斜杠。逐字前缀下保留单点，只有反斜杠分隔分量。逐字盘符后的第一条根斜线可用正斜杠，例如 `\\?\C:/a/b` 只有一个分量 `a/b`。逐字盘符自带根，盘符后直接跟普通字符时按不透明的逐字前缀处理。普通路径折叠重复分隔符和内部单点，保留开头相对单点和所有双点。根不在 parts 内。Windows 的单个前导分隔符有根但不绝对，只有盘符没有根也是相对路径。UNC 共享自带根。结果不表示系统接受该拼写。分量视图无法还原尾分隔符，须保留原值。

`target.strip_prefix(base)` 按完整分量去前缀。相等返回 some([])，失败返回 none。`target.relative_to(base)` 从目录 base 出发，忽略开头相对单点，用双点退回公共分量再追加目标尾部。无法倒退的基准双点、设备和逐字前缀拒绝相对化。两操作均要求平台、根状态、前缀类型和原始前缀完全相同，不折叠大小写。结果仅供词法计算，双点和链接都可能越界，访问仍由宿主核验。

#### 原始路径操作

下列方法的接收者均为 `OsString`。只计算已有值，保留原始单元、大小写和嵌零。词法操作不能代替访问授权。

| 操作 | 结果和边界 |
| --- | --- |
| `parent()` | 返回 `Option[OsString]`。去掉最后一个分量和它前面多余的分隔符、内部单点，保留更早的原始拼写。根、单独前缀、空路径和 Windows 的 `C:.` 没有父路径。单个相对文件名和 `.` 的父路径为空串。`C:./a` 的父路径是 `C:.` |
| `file_name()` | 末分量为普通名称时返回 some，末分量为单点、双点或没有分量时返回 none |
| `file_stem()`、`extension()` | 按文件名最后一个非首位的点拆开。`.profile` 保留整个主名，无扩展名。`a.tar.GZ` 得 `a.tar` 和 `GZ`。`file.` 有空扩展名。没有文件名时两项都返回 none |
| `base.join(tail)` | 跨平台返回 none。同平台返回 some。Linux 绝对路径、Windows 有前缀的路径会替换基准，Windows 只有根的右侧保留左侧前缀。其他情况下追加，必要时插入该平台分隔符，裸盘符直接接相对名。右侧为空仍可补分隔符 |

Windows 逐字基准拼接非空且无前缀的右侧时，按反斜杠重组。右侧有根则先丢弃基准分量。右侧单点忽略，双点只弹出末尾的普通分量，无法弹出时忽略。已有的单点、双点不主动折叠。普通拼接保留右侧各分量的原始拼写。

#### 路径列表

`os.join_paths(items: paths, windows: win)` 返回 `Result[OsString, PathListError]`。目标平台由调用方指定，错误下标从零开始，指向首个无法拼接的项。平台混用报 `wrong_platform`。Linux 用冒号分隔，项内含冒号报 `separator`。Windows 用分号分隔，含分号的项加双引号，含双引号报 `quote`。

`value.split_paths()` 返回 `List[OsString]`，按原值所属平台拆分，保留首尾及相邻空项。Windows 双引号切换引号状态且不写入结果，未闭合时一直读到末尾。空列表和单个空项都拼成空串，空串拆成一个空项。要区分两者，调用方应另存项数。两种操作均不读写环境。

### 19.2　授权环境

[示例](examples/startup_info.x)的 `need env: os.Environment@1` 是提供方依赖。导入模块不会读取本机信息。运行时接入见 R13。

- `snapshot(names)` 返回同一启动时点的 `Snapshot`。args 为宿主明确传给该应用的参数，按顺序保留空值，不含宿主命令行。cwd 为授权的启动目录。variables 按请求顺序逐项返回 `Variable`，含重复项，空请求不枚举变量。保留请求的名字。已授权但缺失为 none，有值但为空为 some(空原值)。键匹配遵循目标系统，Linux 逐字节，Windows 按系统环境名规则。禁止读取其他线的配置。
- `directory(name)` 逐项请求 home、temp、config、data、cache。缺失时返回 not_found，不创建目录。返回值不附带文件权限。`version()` 返回放行的操作系统版本文字，不拼入用户名、主机名和环境项。
- 授权按实例、调用方和项目检查，快照含未放行项时整次拒绝，返回 policy / permission_denied，不泄露其存在性。变量名为空、含等号或零、平台不符以及未知目录键报 library / other("invalid_argument")。操作名为 os.snapshot、os.directory 或 os.version，字节进度不适用。仅真实系统错误携带相应原始码。所有操作只读，禁止通过修改进程全局环境或工作目录实现。

## 20　`std.window`

X41 是平台中立的小窗合同和可离线运行的消息处理代码。需要通过 `need ui: window.Desktop@1` 取得真实窗口，导入模块不会连接桌面或装载浏览器。示例见 [窗口输入](examples/window_input.x)。实际窗口提供方与线程验收另见 R41 和 GUI1。

### 20.1　窗口和消息

- `fire ui.open(title, size)` 经授权在所属 UI 线程创建单个窗口。Size 的宽高按逻辑单位计，各 1–16384，scale 为千分比 250–8000，1250 表示 125%。检查后由适配器换算物理像素。初始化失败不交付编号。没有可用桌面返回 library / other("no_desktop")，未获授权返回 policy / permission_denied。不得因此回退到其他桌面、外部浏览器或开放调试端口。
- WindowId 为正数，作用域限同一提供方和实例，不携带原生句柄。每次打开分配新编号，禁止复用。提供方验证调用者、代际和授权。切换或重载新的预览文档必须另开新代。旧消息和响应不得传递给新代。
- `ui.next(id)` 返回已排队的下一条 Message，暂时为空时返回 ok(none)，通过宿主事件通知继续处理，不忙轮询。按窗口从 1 起分配严格递增序号，可有间隙，不能回绕。尺寸和连续移动可合并，不得越过按键、提交、焦点和关闭边界。失去消息不能伪装成空队列，队列无法继续时应报告 too_large 并安全关闭。
- `window.begin(id, size)` 建立本地 View。用可变接收者 receive 依次应用消息。编号不符、序号重复或倒退、已经关闭的消息均为 ignored。有效的新序号即使因失焦或尺寸无效被忽略也已消耗。key 的 name 使用物理键名（如 Enter），down 与 repeated 表示方向和重复，不能从按键推断文字。pointer 为相对客户区的逻辑坐标和主键按下状态。需要原始按键或坐标时，在 changed 后读取本条输入。
- composing 只更新输入法组合串，commit 清空组合串并产生一次 submit。失焦丢弃组合串，失焦期间不接受键盘与文字。按回车选词不得重复提交。close_requested 清空焦点和组合串，只产生一次 request_close。调用端发出 `fire ui.close(id)`，其成功只表示收到关闭请求。在途期间只接受 closed，最终 ended 一次。直接收到 closed 也能结束。界面线程不得同步等自身退出。撤权和异常退出停止生产、拒绝新消息、等待已进入的回调离开后再释放资源。

### 20.2　预览

`fire ui.present(frame)` 的 TextFrame 仅含窗口号、正递增 revision 与最多 1 MiB UTF-8 正文。提供方在实际显示前核验当前代与窗口，按 `frame.accepts(id, previous)` 对照上次成功版本（初值 0），串行显示成功后才推进版本。迟到的旧帧不能覆盖新帧。预览只按文字显示，HTML、链接、文件名、脚本、工具调用和设置指令都没有执行语义。与设置、授权、外部网页的输入、存储和通信分开。未来的 WebView 不继承此接口以外的权限。

错误用 system.SystemErr，操作名为 window.open、window.next、window.present 或 window.close。错误区分无桌面、平台不支持 other("unsupported")、无效尺寸 invalid_length、消息超限 too_large、旧代或版本 invalid_state、已结束 closed。只有实际系统错误有系统来源，关闭和显示结果不明时不自动重放。

## 21　标准流、终端与时钟

### 21.1　有界复制与分段

`std.io` 沿用第 17 节的顺序读、精确读、定位和全量写。以下方法只改变接收者，失败时保留原内容与位置。参见[分段示例](examples/scatter.x)。

- `Buffer.read_vectored(lengths: List[I64]) -> Result[Option[List[Bytes]], BufferErr]` 先检查所有长度，任一负数均报 invalid_length。依次读入各段，段数不变，剩余段可为空。不对各段上限求和。只要有正长度且无数据，按是否结束返回 none 或 would_block。全零或空请求成功且不消费数据。
- `Buffer.write_vectored(parts: List[Bytes]) -> Result[I64, BufferErr]` 等价于顺序写入拼接后的前缀。开放时空请求成功写入零字节，非空完全写不进报 would_block。已有进度则返回实际总量。结束后包括空请求均报 closed。
- `Buffer.copy_from(source: Cursor, limit: I64) -> Result[Cursor, BufferErr]` 最多复制剩余量、限额和可用空间三者中的最小值。使用返回的游标继续，传入的游标值不变。负限额报 invalid_length，负位置报 invalid_state。已结束报 closed。开放时零限额或已到末尾即使缓冲已满仍成功，非空完全写不进报 would_block。

### 21.2　标准流和终端

`std.system.Console@1` 是显式依赖，由宿主按实例和键分别放行 `Standard.input`、`output`、`diagnostic`。不隐式继承控制协议、工具 JSON 或日志通道。嵌入式宿主需[单独绑定](../runtime/core/streams.md)。见[控制台示例](examples/console.x)。

- `info(stream)` 区分 redirected 和 terminal，终端尺寸以字符格数表示，未知为 none。只有明确支持时 color 才为真。查询失败返回 SystemErr，不能靠猜测开启控制码。提供方不得给重定向自动添加颜色、换行或编码转换。
- `read(len, mode)` 从输入读取至多 len 字节，使用 ReadChunk 的 EOF 规则。`normal` 不改变模式。`hidden` 临时关闭回显，`raw` 请求临时原始模式，两者只适用于终端。取不到原设置或无法切换时读前失败，禁止降级成回显。互斥持有模式直到恢复，包括成功、失败、取消、撤权和换线。恢复失败不得报告成功，停止继续借用，清理与审计不得记录输入。关闭回显本身不保护 X 返回值，不能把私密数据作为工具结果。
- `write(stream, parts)` 只向输出或诊断流依序写原始字节，允许短写，返回已接收总量。非空请求不得以零进度成功。`flush(stream)` 只推进该输出流的缓冲，不能保证持久化。读、写、刷新都需要 fire。read 长度和 write 总量为 0 到 4194304，写最多 1024 段。零请求不探测 EOF。先核权、检查方向、长度和总量，再接触设备。
- 错误操作名为 `console.info/read/write/flush` 中相应的一项，沿用第 18 节。部分进度与实际系统码按证据保存。中断后只能在确认没有进度且调用仍有效时重试。管道背压要能取消，不能把暂时不可用当成 EOF，不能重发已经写出的前缀。

### 21.3　日历、时区与单调截止

`std.time.deadline(start: Duration, delay: Duration)` 从同一单调时钟域的非负读数和非负等待计算 `Option[Deadline]`。纳秒相加超出 I64 时返回 none。`Deadline.remaining(now_tick)` 到期为零，负读数或负截止返回 none。不得与 Unix 时间相减或跨实例、重启复用。

`std.system.Clock@1` 的 `tick()` 返回非负单调读数。`sleep_until(deadline)` 只用该域的绝对截止，返回真正醒来时的单调读数。已到期可立即成功，提前唤醒重新比较原截止，不能重新累计完整等待。系统时钟校正不得提前完成等待。取消、撤权或换线不交付迟到的成功。负截止报 invalid_length。系统休眠期间经过的时间按该提供方单调源的实际推进计算。

`zone(name, year)` 按名称和公历年向提供方请求带版本的 `std.date.ZoneTable`。名称是数据标识，不能作为文件路径打开。规则应覆盖所请求年份及换算所需边界，无法提供时报错，不回退为本机时区。时间错误分别使用 `clock.sleep_until` 和 `clock.zone`。没有内置完整时区数据库。

`ZoneTable` 在 UTC 半开区间 [start, end) 内有效。名称、版本非空，转换点严格递增且位于内部，偏移是 -1439 到 1439 的整数分钟。`offset_at(t)` 从变更时刻起应用新偏移。`resolve(local)` 严格检查日历日期，并要求用最大正负偏移得到的候选都在有效范围内。规则无效、日期非法、覆盖不足分别为 invalid_rules、invalid_date、outside。候选按所处区间校验，零个为 skipped，一个为 unique，两个为 repeated，先后按 UTC 排序，超过两个报 invalid_rules。由调用方决定跳过、改期或在重复时间中选择。原有 `DateTime.to_instant(Zone)` 的兼容规则不变。

## 22　目录观察和快照对照

`std.os.Changes@1` 是目录授权下的资源接口。`open(path, capacity)` 申请一个观察代，容量 1 到 4096。沿用 Files 的逐段核权、所有者调用与关闭规则，只观察一层。监听先于首次枚举建立。`WatchId` 不能跨键、实例或代复用。`now_ms(id)` 给出该观察域的非负单调毫秒，`next(id, timeout_ms)` 等待 0 到 30000 毫秒。关闭、取消、撤权后停止投递，按调用的正常取消规则结束，不能把失权当作目录空了。

`snapshot(id)` 返回 Listing。root 是当时核对的目录身份，epoch 为非空观察代标识，sequence 是本次已覆盖的非负序号。只有全部条目已取到且与通知交接无缺口才标 complete。枚举中发生变化时保留未覆盖的通知，无法保证则返回不完整，重新枚举。禁止截断后当作完整。根被替换或无法再核实须报告 invalidated 或错误，不能悄悄切换。重启换代须重新取得完整快照。若用[单批原生扩展](abi-examples/watch/README.md)，两次建立间的空档必须按丢失处理。

`Hint.changed` 表示已有变化，序号逐一递增，tick 为观察时刻。队列满或底层丢失必须明确返回 overflow，直到成功重扫前不得恢复普通投递。timeout 表示没有等到变化，cancelled 表示观察终止。`Pending.decide` 以相同域的 now_ms 合并通知，最后一次变化后 50 毫秒或首条变化后 500 毫秒取较早者。超过截止、丢失、序号中断或无效计时触发 rescan。idle 仅表示没有积压。调用者不能把 timeout 当成完整性证明。

[双端 CLI](examples/changes.x) 的 compare 只接收两份快照，不接受系统路径。`Listing.compare` 拒绝不同平台、根变化、同代序号倒退、不完整快照、重复原始名和空身份。跨代只比较完整快照，不推算中间事件。同名对象缺少身份、身份改变或类型改变归入 conflicts。身份相同但元数据变化归入 modified，不能据此证明内容未变。missing 按旧枚举顺序，其余按新顺序。任何结果都不直接触发删除、重命名或覆盖。

```text
x run spec/examples/changes.x decide --json '{"pending":{"sequence":4,"first_ms":null,"last_ms":null},"hint":{"changed":{"sequence":5,"tick":100}},"now_ms":112}'
```

返回截止 150 和待处理状态。原始名采用 OsString 的 JSON 表示，Linux 二进制为 Base64，Windows 为 UTF-16 单元数组。compare 的参数为 baseline 和 current。离线用法不需要目录授权。[实时示例](examples/monitor.x)使用同一组计算，需宿主提供 Changes。

## 23　`std.ipc`

### 23.1　消息与身份

`Links@1` 绑定 Windows named_pipe 或 Linux unix_socket，一个键对应一个已审核的本机端点、角色、用户边界和协议。connect 主动连接，accept 仅接收一条已核准的连接。实际地址来自宿主，不能通过本机接口转向网络管道、远端主机或任意路径。先用操作系统提供的凭据核验对端，再交付 LinkId。无法确认身份时拒绝。`peer` 返回不含系统句柄的 principal 和 incarnation，进程号、路径和自报字段均不能证明身份。连接更换必须换代。

消息用四个小端字节表示无符号正文长度，最大 4194304 字节。`frame_length(header)` 只接受完整四字节头，超限返回 none。先核长度再分配。每次 send 只提交一个完整消息，头与正文不可与其它消息交错。部分发送后结果不明时停止该连接，不盲目重发。receive 将空 message、timeout 与正常 eof 分开。超时保留未完成帧，半帧断开、长度超限或损坏返回错误并终止，禁止把残片当成下一帧。timeout_ms 为 0 至 60000，零只查当前状态。

### 23.2　视图

`Views@1.open` 的 source 为预先放行的对象或收到的转交票据。`Region` 用非负 I64 字节偏移和长度，打开长度必须大于零。`fits(size)` 和 `subrange(child)` 先核上界再相加，空子范围可以位于末尾。视图内所有偏移都相对于本视图。不得因页对齐扩大可访问区间。read 只给独立 Bytes，write 只接收已有数据，单次最多 4 MiB。不暴露地址、页引用、可执行映射或跨线共享可写值。见[前缀快照](examples/mapped.x)。

`Rights.snapshot` 固定打开时的只读副本。read 是对授权对象的只读访问，update 才允许写。restrict 只允许 `permits` 指定的同级或缩权方向，转为 snapshot 时先固定副本。private_pages 的写入不落回原对象，禁止以 flush 假装持久。shared_pages 需要另外放行，提供方负责同步，flush 成功只表示该范围已要求回写，不保证目录或硬件已同步。

提供方使用稳定对象并逐次检查有效长度。对象缩短或底层变化不能造成越界、进程崩溃或访问别的对象。不能安全保持活视图时拒绝或要求显式快照。取消只撤销交付，不允许立即复用内核仍持有的缓冲。阻止新借用，等映射、固定页与在途操作全部释放后才能认定排空。

### 23.3　受限转交

`destination` 只为当前链接签发 Destination，不能由 Peer 或地址换得。`offer` 指定已核准的收件通道、原视图的子范围和缩减后的权限。发送方、接收方、对象和本次转交均需单独放行。限同一服务管理域的本地通道，禁止跨主体时隐式继承权利。私有页只能转交独立快照，不能把快照变成活对象。

收件方用 `take_ticket` 接收宿主管理的带外凭据，超时为 none。普通消息中的数字不是凭据。`Views.open(transferred)` 只对指定收件实例、调用、键及代生效，范围相对于转交子区间，再次核权后至多消费一次。不得通过重新打开改变共享方式、扩大范围或增加写权限。关闭、撤权、拆出与换代回收未领票据，禁止迟到回复进入新代。已授出的活视图保留对原授权的依赖。close 幂等，调用结束时宿主回收。

### 23.4　目标专用包

[Windows COM](abi-examples/win_com/api.x) 的 Objects 按已审核的类、接口、成员与参数布局绑定。线程归属由宿主维护，单线程单元必须在所属线程调度和释放，跨单元使用需要正规封送。不得把输入字节当成接口指针。失败保留实际 HRESULT 与来源。

[Linux D-Bus](abi-examples/linux_dbus/api.x) 的 Proxies 分开授权 session 和 system_bus。服务名、对象路径、接口及允许的成员、签名由绑定决定。打开时固定唯一所有者，调用前校验参数，回复要核对来源、调用序号和授权代。所有者改变时旧代理失效。无文件描述符转交权限时拒绝附加句柄。

两个包只提供 X 声明和示例，不能仅凭安装包获得权限。超时不保证对端没有执行，取消和失败不得自动重放。未实现的平台设施应拒绝绑定，不能假装成功。

## 24　`std.jobs`

本模块把任务策略写成纯 X。默认不安装服务、不写启动项、不启动进程。[计划示例](examples/planner.x)可以离线执行。真实监督需要独立的 `Supervisor@1` 提供方。进程请求沿用 [Sessions](fs.md) 的放行和进程树规则。

### 24.1　意图、单实例与启动

`Intent` 由 task、operation、os.Spawn 请求和 lifetime 组成。task 是稳定任务名，operation 是该次业务操作的幂等键，均不能空白。单实例范围是经过认证的调用主体、监督者和任务名，不能靠 PID、显示名或客户端自报身份。foreground 只在前台运行，supervised 要另行明确授权。服务管理器不可用时可新建前台任务，禁止自动将原任务注册为常驻。

`claim` 先校验权限和完整意图，再以不可分割的方式检查历史回执、当前登记和未完成任务，登记后落盘才返回。`Intent.admit` 只判断同一作用域的当前项。相同操作号、相同意图复用登记，参数变更冲突。旧任务仍在运行或结果未确认时，新操作号得到 busy。已完成并确认后可以分配新代。已确认的历史操作号仍须去重。查不到可靠历史不能自动发起第二次。纯值判断不能充当锁。

`Lease` 绑定调用主体、监督者、正的授权代、任务名和操作号。granted 与 existing 都须返回原登记的身份。`start` 仅在原子地将 reserved 改为 starting 并持久化后启动一次。重复请求返回原操作状态，不得重新启动。已写 starting 但无法证明进程状态时标 uncertain，等待核实。进程启动失败沿用 ProcessFailure。stop 幂等，只作用于已验证的登记。撤权、重连和升级不得借旧代标识控制无关进程。

### 24.2　输出和恢复

`inspect` 查询可信进度，`next(lease, sequence, timeout_ms)` 从最后已提交的序号之后读取一项，零到 60000 毫秒，超时为 none。每次最多 4 MiB，按 os.Channel 分开两路或标识终端。状态事件不带通道和字节。心跳不伪造进度，失联不代表退出。监督者要有队列和存储上限，历史缺口必须明确报告，不能从最新片段假装连续。

`Progress.accept` 接受从 1 开始的连续序号，拒绝重号、跳号、跨代、溢出和终态后更新。调用方把输出、序号和状态一同持久化，再对外提交结果。`recover` 仅对已经由监督者匹配完整意图的登记使用。未启动才可 start_once。运行中的已授权常驻任务可 reconnect。starting、uncertain、身份不符或进度矛盾时 verify。终态未确认时 deliver，只能按原业务操作号幂等交付，不能重新启动。

先将终态与业务结果去重写入持久存储，调用 `acknowledge` 确认同一登记和终态序号。监督者应允许重复确认。得到成功证据后用 `Progress.confirm` 在本地标记并落盘。回执丢失时重查、重发同一确认，不能重做外部效果。`Budget.backoff` 在同一单调域内按 1、2、4、8、16 秒限制连续重连，提前、超限或溢出返回 none。超过预算需明确恢复，不得把监督者重启当作自动重置预算的依据。

### 24.3　定时补跑

`Schedule.due(now_ms, through)` 使用固定的非负 UTC 毫秒原点、正间隔和持久槽号。首槽为零，初始水位为 -1。日历规则另用第 21 节，睡眠和超时仍用单调时钟。任务名、不可变计划版本与槽号共同组成稳定操作号。修改计划必须显式迁移或分配新版本。

latest 只执行最后一个已到期槽。skip 跳过过去的槽，恰好在边界时执行当前槽。bounded 按最早未处理槽依次给出 1 到 64 项。`Batch.through` 是整批完成后才可提交的水位。中途失败最多保存已连续完成的部分，恢复时按原槽号查登记。时钟回拨不降低水位。未来原点与重复查询均可能给出空批次，空批次不代表失败。

[工作目录助手](examples/workspace_helper/README.md) 用公开接口组合 Changes 和 Supervisor。消费方按完整登记与序号持久去重，保存成功再确认。换线和恢复时保留尚未确认的输出，查询远端进度不会跳过本地尚未处理的事件。

## 25　`std.gui`

[控件与编辑器](../std/x/gui.x) 和 [双窗口临时文本工具](examples/notebook.x) 只依赖原生窗口合同，不需要 WebView。构建用 `x build spec/examples/notebook.x --offline --out target/notebook`。运行时绑定 desktop 到 Native@1，依次调用 open(false)、open(true)，串行调用 step() 至返回 ok(false)。关闭一扇后可单独重新打开。正文只留内存，退出不持久化。部署时另验平台提供方。

### 25.1　Native@1

- open 分配属于当前调用方且不复用的正 WindowId。next 在窗口间公平取 Notice，无事件时到期返回 none。超时单位毫秒，负值拒绝，零为探测。UI 线程持续处理平台消息，不等待 X 调用。原生控件和自绘控件使用相同语义。
- present 按 id 和递增 revision 原子替换整帧。坐标是客户区逻辑单位，左上包含、右下不含，缩放在平台层做一次。提供方按角色、名称、选区、禁用状态、焦点向辅助技术公开控件。分发一次用户动作只能产生一个语义操作，平台已发 invoke 时不再重复投递同次指针激活或快捷键。剪贴板请求、确认框只能由 perform 处理，拒绝其余效果、未显示帧、错误实例和旧版本。检查真实焦点与授权，不信任应用自报。禁止将读取结果广播给其他窗口。
- 每窗 sequence 从正数严格递增。按键、输入法和生命周期按序消费，选区、菜单、滚动、粘贴和确认答复必须匹配当前帧。IME 合成文本仅预览，提交一次 commit，换行、删除和替换由平台选择标量区间后提交文字（删除提交空串）。候选期间 Enter 不激活按钮。平台需在 UTF-16 或字节偏移与 Unicode 标量间转换，并避免拆分组合字符。
- close_requested 仅表示意向。脏窗口等待 confirm_close 的 answer；拒绝则重新显示，确认才请求 close。关闭完成投递 closed，丢弃旧编号后续消息。平台失败返回 SystemErr，调用者停止当前循环并核实窗口状态，不能盲目重放操作。解绑或实例结束回收所属窗口和回调。

### 25.2　Editor

editor 和 handle 在 X 内维护选择、文字、焦点与主题。正文上限 65536 UTF-8 字节，超限不截断。Ctrl+A/C/V 对应全选、复制和粘贴。Tab 依次切换编辑区、菜单、清空按钮。低于 160×96 任一维度只保留编辑区，宽度达到 480 且高度足够时增加逐行预览。失焦清除合成串，过期粘贴不写回。双窗口互不共享正文。

## 26　`std.web`

[消息策略](../std/x/web.x) 与 [双窗便签](examples/pages/pages.x) 共用 Browser@1。构建用 `x build spec/examples/pages --offline --out target/pages`。发布时另附同目录 index.html、page.js 和 page.css，入口相对于只读资源根。绑定 browser，对 Pages 依次调用 open(false)、open(true)，循环串行调用 step()，均关闭时结束。无提供方时只可检查和构建，不应获得系统权限。

### 26.1　文档和消息

- 仅在受信本地应用的顶层文档初始化 `window.xloom`。宿主按部署清单、实际来源、主框架、实例和当前授权生成 Source，禁止从 JSON 反序列化授权。精确匹配资源、禁止跳转和子框架，设置、授权、预览、外站各用隔离存储且不注入此桥。默认拒绝网络、下载、权限请求与任意路径访问。无桌面、无引擎、门户缺失、拒绝与超时各自返回错误，不改用权限更高的路径。
- 公共 JS 对象提供只读 document、send(packet)、receive(callback)。document 为 {id, generation}，均为 1 至 9007199254740991 的整数。id 是 WindowId 的数值。每次刷新、导航或换线重新签发更大的 generation，编号耗尽时关闭。旧文档销毁时先断开回调、取消选择、撤销引用，再送 refreshed 或 detached。新框架不得读到旧消息。终止或撤权后丢弃 Gate。
- send 只接收 Message 的六个字段。严格 JSON、UTF-8，整个包最多 512 KiB，拒绝缺失、重复、额外字段和非法类型。版本为 1，number 在同文档内正整数严格递增，范围同 id。一窗至多一项在途。submit 只回显非空白文字，最多 65536 UTF-8 字节；pick 需要用户手势与单独选择授权，payload 为空。取消用原号、action 为 cancel、payload 为空、cancel 为 true。普通请求 cancel 为 false。拒绝不执行操作，取消不承诺已经回滚，业务端不能自动重试。
- receive 仅交付 Reply，包含 document、number、text 和 file。file 为 null 或 FileRef。选择成功时宿主在内部将不可猜 token 绑定至单个调用方、文档、选择请求和所选只读对象。不得传递绝对路径、原生句柄或访问同目录的权力。示例仅展示结果，不打开文件。取消、失效和迟到结果立即释放。对话框由平台异步发起，不阻塞其他窗口。
- X 的 Gate 检查消息顺序、内容及身份一致性。系统提供方在入队、系统操作与实际交付时独立核对当前来源及授权，按文档串行调度。deliver 即使通过 X 检查也不能跨代。重复或过期结果不得投递。应用失败时停止分派、撤销本次会话并回收未交付引用。

## 27　`std.vault`

[身份与凭据](../std/x/vault.x) 和 [配置变更示例](examples/profile.x) 只处理公开元数据。普通应用不得接收凭据正文。三个接口独立放行，访问权不蕴含管理权。本文只定义 X 与宿主的边界，系统后端另验。

### 27.1　身份和存储

- Identity.principal 返回当前授权主体及组，authority 标明标识所属的安全域。Windows 和 Linux 使用平台原始标识，不按显示名判断身份。roots 只列出获准存储中的公开证书描述。有效期是 Unix 秒，不代替宿主的信任验证。entropy 一次请求 1 至 65536 字节，使用系统随机源，不能满足精确长度就失败。普通伪随机数不可用作回退。
- Reference 是配置定位信息，不是持有即授权的令牌。Binding 的 instance、caller、subject、authority、grant、target、purpose 分别绑定实例、调用者、主体、安全域、授权代、精确目标和用途。宿主从真实会话、批准的地址和配置查出这些字段，与请求逐项比对。换用户、委托插件、换地址或重定向时重新核权。旧代一律不再授权。网络请求仍服从 [宿主网络规则](net.md)，本接口没有开放原始连接或注入权限。
- Credentials.open 只返回临时资源，check 前重新核实权限，close 幂等释放。资源不能逃逸到状态、事件、其他实例或等待后的调用。所有错误、日志和调试信息均排除秘密。引用、日志中的非秘密标识仍需访问控制。
- 默认平台库受锁、无会话或缺失分别报告 locked、no_session、unavailable。拒绝报告 denied。外部提供方、仅内存和受限文件必须另行明确选择。禁止自动切换。来源是既有宿主配置槽，页面不能指定任意路径。轮换的新秘密由受信宿主获取，不经 X 参数或返回值。

### 27.2　迁移、轮换与中断

Administration.inspect 按稳定操作号返回当前记录。初次检查时核实旧配置、精确目标和权限。返回 original、正 revision、current 等于 prior、无候选。重复操作号对应的意图必须完全相同。transfer 更换存储，rotate 保持存储。每次 advance 由宿主在同一授权下比对 revision 和实际当前代，核实动作合法。并发变更返回 changed，不覆盖。

| 当前阶段 | 正向 | 请求撤销 |
| --- | --- | --- |
| original | stage 创建另一个受保护的候选代，旧配置保持有效 | done |
| copied | verify 由提供方回读并核对 | discard 放弃未激活候选 |
| verified | switch_to_new 原子切换，保留受保护的恢复来源 | discard |
| switched | done | restore 以更高新代恢复旧配置，已失效的引用不复活 |
| restored | inspect，新操作需重新登记 | done |
| uncertain 或记录不一致 | inspect | inspect |

discard 只撤销本次候选，不清除来源。恢复完成后 current 指向原存储，候选为空。轮换涉及外部发行方时，如旧值已撤销或恢复条件不成立，必须拒绝或报告 uncertain，不能把本地切换当作外部回滚成功。中断后重读权威日志，未确认的变更禁止自动重做。done 和 inspect 不可传给 advance。清理旧来源需要额外授权。

## 28　`std.voice`

[声音与输入接口](../std/x/voice.x) 将设备、转写和编辑区分开。[短片段听写](examples/dictation.x) 用单调时钟管理本轮编号，不操作真实发送端。宿主负责采集、平台身份检查和实际许可。IDE 的接入另验。

### 28.1　声音和设备

- Speech.devices 提供一次设备清单。每次热插拔或选择切换更新 epoch，失效设备拒绝，不自动改用另一只麦克风。select 只接受方向相符且唯一的匹配。设备名称仅供显示，虚拟设备和物理设备适用同一规则。
- Audio.open 的 Format 为单声道小端有符号 16 位 PCM，rate 为每秒采样数，volume 为 0 至 100 的整数百分比。不支持的格式或设备应拒绝。capture 的超时是非负毫秒，idle 不表示静音，断开、拒绝和数据分开。设备侧音量检测产生 voice，采样有效性与人声检测分开。usable 仅排除全零、空、奇数字节或超过 4 MiB 的片段，不能判断噪声。play 返回本次接受的完整采样帧数，调用者处理短写。close 释放且幂等。
- 录音、回放、转写、上传须分别授权。local_system 必须可保证本地处理，offline 指定本地引擎。两者不可用时明确失败。只有明确选择 remote 且获准对应服务才可以经受管网络上传。服务名是宿主配置键，不能用任意地址代替，重定向、凭据和代理仍按 [网络合同](net.md) 复核。取消和失效时停止采集，清理临时音频，不保存正文或记录秘密。

### 28.2　听写策略

- begin 用正整数轮次、单调毫秒和 Options。silence_ms 为 0（手动）、3000、5000 或 8000，建议默认 5000。limit_ms 为 1 至 300000，不得超过所选引擎的实际上限。
- 按序传入 sample。只有确认有声音后持续观测到无声达到间隔才转入识别。新语音重置停顿。没有样本时用 tick 检查上限，不把缺失数据当作静音。断开、休眠中断、撤权和失败发送 failed。静音结束不发请求。达到时长限制和主动停止只供手动复核。
- recognize 时只转写本轮有效音频。transcript 有效时先显示，countdown 后满两秒以 tick 领取一次 send。回填时用户已修改草稿则分开保留识别候选，不能覆盖原文。斜杠命令、失焦和编辑仅供复核，Esc 或取消终止本轮。提交前调用方仍须检查当前窗口、轮次、正文和草稿版本未变。旧编号、迟到和重复结果不能再次发送。
- 示例先 start，再按录音、编辑和焦点事件 update，返回 recognize 后调用一次 transcribe。示例只收最多 4 MiB 的 16 kHz 片段。识别失败保留原稿，开启新轮须新编号。回调不直接发送消息。

### 28.3　剪贴板与热键

Input 由宿主验证实例、窗口、焦点、用户手势和授权。Controls.take 仅为客户端重复过滤。手势须绑定具体操作并一次消费，失焦不得读取。全局快捷键注册单独授权，冲突不撤销旧注册。新注册成功后用 replace 切换并注销旧编号。窗口关闭、撤权或代际变化时由宿主回收关联操作。

## 29　`std.media`

[媒体与文档](../std/x/media.x) 以受限数据接口传递内容。[单页预览](examples/viewer.x) 仅依赖 Media@1。提供方须先检查调用者、输入大小、文件头和解压后尺寸再分配。请求 Budget 是上限，须与宿主限制取较小值，不增加权限。

- max_bytes 为 1 至 64 MiB，max_pixels 为 1 至 16777216，max_pages 为 1 至 10000。按除法检查每行和总长度，禁止溢出后截断。输入、输出、临时分配和并发占用另受宿主总量约束。超限、损坏、需要密码、不支持、超时和取消均应可区分。取消或撤权后停止工作、释放缓冲并拒收迟到结果。
- PNG、JPEG 解码产生从上到下、非预乘 RGBA8。行距以字节计，最少为宽度乘四，行末填充须由提供方清零。Raster.valid 核对结构与长度，不验证像素来源或填充。编码 JPEG 使用不透明输入，拒绝无明确背景的透明像素。
- PDF 单页从 1 起算。页数、请求页和返回页均校验。只渲染静态内容，不运行脚本，不访问附件、外链、本地文件或网络。普通图像不带页码。打印使用独立授权和正操作号，重复请求不得产生第二份任务，提交结果未知时先查询平台再决定。
- 字体 family、语言和基础方向由 Style 指定。字号、字形位置以千分之一像素计，换行宽度和输出尺寸以像素计。Layout.valid 校验标量范围和字形条目上限，允许连字、组合簇与视觉逆序。提供方另核字体访问、回退、字体标识、坐标、裁切及实际内存，不信任调用方自造布局。
- Output.capture 与打印分别放行。own 只允许本实例当前窗口，不得裁桌面冒充自有窗口。desktop 需要独立授权及准确显示器标识。Consent 是比对条件，真实许可由宿主签发并在采集和交付时复核，绑定调用者、代和一次操作。受保护内容不得交付，撤权或门户拒绝不换后端重试。Shot.accepts 再次核对来源及内容尺寸。视频与相机采集另见设备阶段。

### 29.1　独立文档进程

[单页阅读器](examples/read_pdf.x)使用 `std.media.PdfRequest` 和受信的 `std.process.Program@1`。[Windows 文档程序](../ide/desktop/document/README.md)适合用户已核准本机路径、需要提取文字或一组页面图的情形。原有 `Media.pdf` 仍对传入的字节渲染一页。两种接口不能相互推导权限。

- `PdfRequest { path, picture, first, last }` 的路径是文档路径。页码从 1 开始，两端包含，末页上限 1000000。图片一次至多 5 页。`command()` 生成参数固定为 `--pdf-decode` 的进程调用。UTF-8 JSON 通过标准输入发送，上限 65536 字节，时限 30 秒。构造请求不启动程序、不授予文件权限。
- `read_output(output)` 拒绝非零退出、输出截断、无效 UTF-8 和超过 1 MiB 的回答，再按原请求核对 JSON。已经检查退出和输出状态的进程适配器可以用 `read_reply(data)`。返回 `PdfResult`，含首个页码 first、文档总页数 count、文字 pages 和 PNG 字节 images。只填请求的一种。末页超过文件页数时取到文件末尾，首页越界则失败。文字总数最多 30000 个 Unicode 标量，图片解码出 Base64 后合计至多 600000 字节。只核对 PNG 签名，显示前还须限制像素和内存。
- 程序拥有自己的系统访问权。受信调用者必须批准路径和用途，向用户确认后复核文件身份。不能把可读任意路径的命令直接交给不受信方。进程取消或退出异常后不使用部分输出。

## 30　`std.release`

[离线应用清单](../std/x/release.x) 把构建机、目标平台和交付内容分开。locate 从宿主已验证的 Tool 清单按名称、精确版本、host 和 target 找唯一工具。定位使用构建机平台的绝对原始路径，不搜索工作目录或 PATH。实际运行前提供方须核对许可、文件身份、工具版本与锁定摘要。

Manifest 格式 1。application 包的入口为 executable，toolchain 为 compiler_tool。禁止另一种入口或工具混入。每个 bundled 依赖按完整归档路径与 library 一对一锁定，provided 在安装目标核验系统版本。成品不能要求构建机的编译器或开发目录。文件和工具的 digest 为 32 字节 SHA-256，X 只检查声明长度及引用一致性，真正的内容、签名、来源、平台格式和依赖须由受信提供方核验。文件角色不能仅靠后缀或清单自报判定。

- 文件名是可移植的归档内部标识，每段 1 至 100 个小写 ASCII 字母、数字、下划线、连字符或点，不以点开头或结尾，禁止 Windows 保留设备名。段间用单个斜杠，总长最多 240 字节。产品和版本各用一段。用户原始路径和显示名称不受此标识格式约束。
- 验证重复、文件与目录前缀冲突，先减预算再继续，不按不可信数值预分配。Limits 的 count 分别约束文件和依赖项数，packed、expanded 限总字节，single 限单个文件解包大小。
- 提供方在解析前限制清单体积、字段和嵌套，解包到受管新目录，拒绝未登记文件、链接、特殊节点和重解析点。按实际输出逐块计量并核实最终摘要、大小和集合。缺库、来源不明、权限扩大或异常退出时保留当前可用版本。

### 30.1　单文件应用的成员表

[单文件引导](../ide/desktop/bundle/README.md)使用独立的成员表。文件顺序为本机启动模板、其余文件、UTF-8 JSON 成员数组、换行符、数组的十进制字节数和 ASCII 标记 `XLOOMPK1`。新模板要求每个 Member 给出 path、size、checks。已导出的旧成品继续使用自身的原引导，不能混搭新旧模板和清单。

`member_path` 沿用第 30 节的可移植名约束，额外允许大写 ASCII，比较时忽略大小写。`checksum` 给出块的 SHA-256 小写十六进制。`member` 从文件首字节起每 1 MiB 一块，末块按实长，空文件零块。流式来源也按这个规则分块。`trailer` 检查首项为指定的非空模板、路径、成员树、分块数及校验值格式。共 2 至 4096 项，文件内容合计至多 512 MiB，成员表至多 1 MiB。启动器独立检查字节总量、边界和逐块内容。自带校验值只发现损坏，签名产品的发布者、权限和系统依赖仍按第 30 节核定。

## 31　`std.slots`

[双槽升级](../std/x/slots.x) 和 [安装决策示例](examples/installer.x) 面向应用级替换。已有 std.upgrade 的线级热换不变。示例每次从 Launcher@1 查询权威记录与真实证据，只请求一步。不能信任应用自报的授权、健康结果或版本。

1. 提案锁定操作号、产品、旧新版本、两个不同槽、成品摘要、权限清单摘要和旧配置版本。两种摘要均为 SHA-256。受信界面展示来源、版本及权限差异后明确确认，授权只对本次完整提案有效。拒绝不启动安装。回退同样由宿主核权。
2. confirm 后 stage 到非活动槽，backup 保护旧配置，convert 只迁移副本并生成更新配置代，switch_slot 原子公布槽与配置的组合。实际切换前核对来源、签名、依赖、目标、授权、配置和服务状态。
3. 新版本启动后在截止时间内由稳定启动器确认健康。pending 时 probe 表示查询，不得反复启动。失败或撤销恢复旧槽及配套配置。通过后 mark_healthy，再 commit。成功后仍保留回退材料。回退不得覆盖后来用户的修改，发现不一致先 inspect。
4. 持久记录需绑定操作号和递增 revision。advance 必须在锁内重核前置版本与证据，校验下一步，动作与日志可恢复。中断后重新读实际槽、配置和日志。前置冲突、部分结果不明或返回状态不符时停止写入。切换前 discard 仅放弃候选，切换后 restore 回到受信旧版。旧授权代不得复活。卸载不自动清除用户数据。

开发验证使用两个平台的真实 xhost 与临时 X 启动器替身。各 1000 轮，每轮重置模拟状态、7 次推进、2 次完成查询，10000 条请求外另查计数。每端 7000 次变更，无丢失或多推进。Windows 首轮 21.68 ms，P50/99 为 10.08/12.30 ms，最大 21.68 ms，抽样句柄均为 119。WSL 首轮 29.97 ms，P50/99 为 9.56/14.44 ms，最大 29.97 ms，抽样文件描述符与线程为 3 和 28。抽样轮次 1、100、500、1000。耗时含控制管道，另有并行回归。另用八阶段合成快照核对回退与冲突。未验证物理断电、真实文件替换、内存峰值、干净机或系统服务。

## 32　`std.admin`

[服务查看器和维护者](examples/service_monitor.x)是两个独立的线。只给 Monitor 放行 `Inspector@1` 不允许提交变更或采集转储。授权范围由宿主按调用人、服务账户、依赖键、平台和授予代固定。普通进程不能自行提高权限。所有编号都是作用域内的引用，不能作凭据。接口错误沿用 `system.SystemErr`。当前发布 X 侧合同，系统提供方由 R30 接入。

1. 每个只读键只选一个目标。`Source` 区分单个服务、进程、注册表值、已知目录、事件日志、性能计数器、XDG 配置、proc、sysfs、journal 与 cgroup 视图。限事先选定的字段，不能传入路径、脚本、命令行或任意日志查询。服务管理器缺失或后端不支持的操作显式报错。PID 重用、对象替换或重新放行须换代，引用不能跟随同名新目标。
2. `sample` 读取状态及授权范围内的指标。account 是正的内部账户编号，不能当作 UID 或提升请求。CPU 单位为千分之一核，内存为字节。服务、容器、父组和物理限制取有效交集。用 `Limit.intersect` 合并同单位上界。无限、确知零、未测三者分开。任一上界未知时只有确知零仍能确定。负量无效，超额用量仍须报告。`Sample.valid` 校验基本形状。
3. `events` 使用过滤后的独立连续编号，首条为 1。limit 为 1 至 128。批次还须带实际目标。空批不推进。目标、代际、编号、关联号或位置异常时 `Cursor.accept` 整批拒绝。日志轮转导致缺口时重新建立快照，不假装没有事件。关联号用于定位受控的源码位置。提供方先过滤后编码，不能附加日志原文、参数、令牌、私有路径、音频或内存内容。另行放行的 `Diagnostics@1.collect` 限单一目标、正关联号与正字节预算，超出宿主上限拒绝。只返回受控报告编号，无法可靠脱敏时拒绝采集。
4. `read` 返回一项受权配置、权限模板、属性或已验证版本，敏感键禁止放行。注册表允许设置和权限，XDG 允许设置、权限和属性，已知目录仅权限和属性，服务允许设置、权限和版本。配置最多 64 KiB。模板、版本与属性位须由平台另行检查。调用方可以用 `Change.valid` 预检。写入须另授 `Maintenance@1`，由宿主对完整变更、操作者、旧状态和作用域重新核对，按调用主体和正操作号持久去重。相同号不同请求拒绝。只允许一次变更，成功后该对象 revision 加一。
5. 不确定是否提交时先查 `receipt` 与实际状态，不自动重发。只有已确认提交才可返回原请求。成功后独立回读并调用 `verified`。撤销须用新号，引用同主体的原回执，`reversal` 要求同一对象和代际且从未再改。宿主须在写入时重新核对全部条件，包括原回执、撤销资格与授权，不能用用户提供的旧值冒充历史。服务升级只引用受信、已验证且兼容的版本，底层沿用 `31 的备份、健康与恢复约束。撤销也不复活旧授权。

## 33　`std.devices`

[设备示例](examples/peripherals.x)的四根线分别观察设备、读一个端点、拍摄一帧和打印一页。每根线只声明必要能力。设备选择、驱动权限与访问模式由宿主核对。接口均使用 `system.SystemErr`，此节发布 X 合同，原生适配在 R31。

1. `Discovery@1` 限授权范围内的清单、变更流和电源观测。一次至多 256 个设备，token 是 1 至 256 字节的不透明标识，清单内唯一。不要用显示名、路径或端口号恢复权限。设备移除、重新插入、撤权及唤醒时，提供方必须使旧引用和未交付结果失效。即使标识相同也必须换代，重新确认身份与授权。
2. 每次扫描返回同一过滤流的水位。下一条事件序号恰好加一。休眠清空清单，唤醒、丢事件、冲突或异常序号时 `advance` 返回 none，此时丢弃旧清单并重新扫描。等待超时不推进。电池单位为千分比，未知独立表示。观察电源不允许设置唤醒或阻止休眠。
3. `Ports@1` 提供受限用户态数据通道。串口独占，波特率 1 至 4000000，其他帧参数由宿主固定。USB 管道号 1 至 255、HID 报告号 0 至 255、蓝牙特征编号为正，均需映射到精确放行端点与方向，不能借编号打开任意设备。驱动不支持、独占忙与权限拒绝分开报告。单次容量 1 至 1048576 字节。读返回空数据、超时、移除三种情况可区分。写入需另授，部分写入只报告已知进度，不能自行重发。
4. `Camera@1` 每次打开绑定单一摄像头。按 `media.Budget` 预检尺寸与总内存，队列深度 1 至 8。包含行尾填充的帧占用乘以深度不得越界。满队列允许丢旧帧，序号严格增加。超时返回 none，设备移除时停止采集并丢弃旧队列。端口和摄像头采用调用内 resource，等待参数为非负毫秒。关闭幂等，撤权和异常退出也必须回收并排空回调。
5. `Printer@1` 在 `media.PageView` 上增加打印机引用、回执查询与取消。操作号为正，提供方按主体、设备代和操作号持久去重，内容冲突拒绝。状态不确定只查回执，不自动重打。受理不等于物理完成，取消也不保证没有输出。禁止未经批准自动切换打印机。

## 34　`std.graphics`

[经纬示例](examples/orbit.x)用 X 构造两组交织的带子。方向键改变相机方位，2D 纹理条留在屏幕上。窗口、无窗口计算和软件对照图分别由 Orbit、Squares、Reference 三根线提供。后两根线不依赖桌面。运行 `x build spec/examples/orbit.x --offline --out target/orbit` 后，可用 xhost 调用 Reference.preview，turn 为 -12 至 12 的整数，结果是按行排列的 256 × 160 RGBA8 字节。软件对照只覆盖示例的两种着色器，不代表硬件性能。

1. `Compute@1.probe` 无设备时返回 none。实际可用的后端由宿主选择，切换到软件必须如实报告。图形权限和计算权限分别放行。无桌面时计算仍可运行。着色器扩展编号只对应已核准的部署资源。验证签名、管线布局和资源预算后才可创建，不允许调用者以任意路径或地址选择驱动代码。
2. `Graphics@1.open` 绑定一次调用内的绘图表面。初始窗口和调整后的窗口都用 window.Size。每轴物理像素向上取整后核对总量。窗口事件序号从 1 开始。最小化后停止提交，恢复时用最新尺寸重建。关闭、换线或设备丢失后停止向旧表面提交。重新打开不得复用旧代的事件、资源或栅栏。
3. `Frame` 打包一次提交所需的顶点缓冲、可选 RGBA8 纹理和绘制列表。每帧最多 65536 顶点、1024 批次、262144 次顶点引用。顶点依次为 x、y、z、u、v 五个有限 F32 和 R、G、B、A 四字节，X 层用 F64 计算，上传时转换，不能按 X 内存布局直读。纹理计入填充，和顶点上传总量不得超过适配器预算或 64 MiB。实际显存须另核对渲染目标、深度、驱动和在途帧开销。
4. `Draw` 按 layer 非递减顺序提交三角形列表，first 从零起，count 为正且是三的倍数。坐标 x 向右、y 向上，深度 0 至 1，初始深度 1，开启深度时按小于测试并写入。无需剔除背面。颜色为 RRGGBBAA，色值按重心插值。textured 用左上原点的归一化 UV，边缘夹紧、最近点采样，与顶点色相乘。blend 使用直通 alpha 的源覆盖。着色器创建失败须报告，不能提交半帧。
5. `present` 成功表示已受理，资源仍可能在使用中。每个表面从帧号 1 开始，`Queue` 最多允许两帧在途。`fence` 成功后按序累计归还，超时不得提前释放。取消、关闭与设备丢失由宿主接管排空或隔离，不能等待模型或持有窗口线程。等待参数为非负毫秒。示例逐帧等待，遇到错误主动 close。
6. `Kernel` 使用一维有符号 32 位整数缓冲，1 至 65536 项，每项上传 4 字节，回读长度相等。内置 square 要求绝对值至多 46340。扩展着色器由提供方检查编号和数据合同。调度有时间和内存上限。异常时保留系统错误、停止使用旧队列，不自动重放。

X 层校验不能代替设备端校验。真实 D3D12、Vulkan、性能与回收验收由 R32、L32 接续。

## 35　`std.bigint`

多大都放得下的整数。`BigInt` 是普通的值，方法都得到新的结果；没有 `+` 这样的写法，用方法。

| 声明 | 说明 |
|---|---|
| `of(n: I64) -> BigInt` | 由普通的整数得到 |
| `parse(s: String) -> Result[BigInt, text.NumErr]` | 读十进制的写法，规则和 `text.parse_int` 一样，没有 `out_of_range` |
| `add`、`sub`、`mul`（`other: BigInt`）`-> BigInt` | 加、减、乘 |
| `div`、`rem`（`other: BigInt`）`-> BigInt`；`div_rem(other: BigInt) -> Division` | 商往 0 取整，余数的正负和被除数一样，和 `/`、`%` 相同；`Division { quotient, remainder }` 一次得到两个。除以 0 时断线 |
| `neg()`、`abs()` | 相反数、绝对值 |
| `pow(power: I64)` | 乘方；`power` 是负数时断线 |
| `pow_mod(power: BigInt, modulus: BigInt)` | 乘方再取余数，中间的数不会变得很大；结果不是负数。`power` 是负数、`modulus` 不是正数时断线 |
| `gcd(other: BigInt)` | 最大公约数，不是负数 |
| `compare(other: BigInt) -> I64` | 小于、等于、大于时是 -1、0、1。相等也可以用 `==` |
| `is_zero() -> Bool` | 是不是 0 |
| `to_i64() -> Option[I64]` | 换成普通的整数；放不下时是 `none` |
| `text() -> String` | 十进制的写法 |

`BigInt` 的字段只给这个模块用：里面不能有多余的 0，`==` 靠它判断相等。乘法、除法的时间和两边位数之积成正比；几千位以内够用。`pow_mod` 的时间和内容有关，不要用来做加密。

## 36　`std.decimal`

没有二进制误差的小数，算钱用。位数不限；`Decimal` 是普通的值。

| 声明 | 说明 |
|---|---|
| `of(n: I64) -> Decimal` | 由整数得到 |
| `parse(s: String) -> Result[Decimal, text.NumErr]` | `[+-]` 加上 `数字+ [. 数字+] [(e\|E) [+-] 数字+]`；指数超出正负 10000 时是 `out_of_range` |
| `of_float(x: F64) -> Option[Decimal]` | 按 `x` 写出来的样子：`0.1` 就是 0.1。`nan`、`inf` 是 `none` |
| `make(units: bigint.BigInt, digits: I64) -> Decimal` | 整数的小数点往左移 `digits` 位；数据库里存分、存厘的数用它换 |
| `add`、`sub`、`mul`（`other: Decimal`）`-> Decimal` | 加、减、乘，没有误差 |
| `div(other: Decimal, digits: I64) -> Decimal` | 除，四舍五入到小数点后 `digits` 位；除以 0 时断线 |
| `round(digits: I64)`、`round_even(digits: I64)`、`trunc(digits: I64)` | 取到小数点后 `digits` 位，负数是十位、百位……：正好一半时远离 0；正好一半时取偶数；直接去掉后面的 |
| `neg()`、`abs()`、`compare(other: Decimal) -> I64`、`is_zero()`、`is_negative()` | 和 `BigInt` 的一样 |
| `to_i64() -> Option[I64]`、`to_float() -> F64` | 有小数部分、放不下时是 `none`；最接近的小数 |
| `text() -> String` | 末尾不带多余的 0：`12.5` |
| `fixed(digits: I64) -> String` | 小数点后正好 `digits` 位，四舍五入，不够的补 0：`12.50` |

末尾的 0 不保留，所以 `1.50` 和 `1.5` 用 `==` 比较是相等的；要固定的位数，写出来时用 `fixed`。

## 37　`std.args`

读命令行参数，帮助由它自动写。它只处理文字，不碰终端，所以能直接测试；和 [run.md](run.md) 第 3 节的 `start` 配合用，也能用在别的地方。

**声明参数**，得到 `Arg`：

| 函数 | 说明 |
|---|---|
| `flag(name: String, about: String)` | 开关，后面没有值 |
| `value(name: String, about: String)` | 后面跟一段文字 |
| `number(name: String, about: String)` | 后面跟一个 `I64`，别的写法报错 |
| `input(name: String, about: String)` | 位置参数，按声明的顺序填 |

`Arg` 的方法得到补充过的新值：`short(letter: Char)` 是单个字母的写法，`default(to: String)` 是没有写时用的值，`required()` 一定要写，`many()` 可以写好几次（位置参数收下多出来的全部，给排在后面的位置参数各留一个）。

**声明命令**，得到 `Command`：`command(name: String, about: String, args: List[Arg])`。方法 `version(release: String)` 加上 `--version`；`with(commands: List[Command])` 加上子命令，可以一层套一层。

**读取**：`parse(argv: List[String]) -> Result[Parsed, Stop]`。认得这些写法：

- `--name 值`、`--name=值`；`-n 值`、`-n值`；开关连写 `-abc`，最后一个可以是要值的；`-vvv`。
- 要值的选项直接拿走下一个词，不管它是不是以 `-` 开头，所以负数可以直接写：`--limit -5`。
- `--` 后面全是位置参数。单独的 `-`、以数字开头的 `-5` 也是位置参数，除非声明了 `-5` 这个选项。
- 有子命令时，外层的选项写在子命令的名字前面，后面的全归子命令。
- `--help` 总是有；没有别的选项用 `-h` 时它也是帮助。自己声明了叫 `help`、`version` 的选项时，用自己的。

`Stop { message, code }` 表示不用往下做了：帮助和版本的 `code` 是 0，写到标准输出；参数写错时是 2，写到标准错误。`message` 末尾已经有换行。文字是英文，名字写错时说出最像的那个。

`Parsed` 的 `command` 是用了哪个子命令，套着的写成 `remote add`，没有子命令时是空的。取值：`has(name) -> Bool`、`count(name) -> I64`、`get(name) -> Option[String]`、`all(name) -> List[String]`、`number(name) -> Option[I64]`。名字没有声明过时断线，因为那是程序写错了。外层和子命令的名字在一起，同名时以子命令的为准。

`help() -> String` 是帮助的全文，不用解析也能拿到。

## 38　`std.cli`

`Terminal@1` 见 [run.md](run.md) 3.1。下面这些是普通的函数，只处理文字：

| 函数 | 说明 |
|---|---|
| `paint(s: String, style: Style, on: Bool) -> String` | 加上颜色或粗体。`on` 写 `term.is_terminal()`，是 `false` 时原样返回，管道和文件里就没有控制字符。`Style` 有 `bold` `dim` `italic` `underline` `red` `green` `yellow` `blue` `magenta` `cyan` `gray`，可以套着用 |
| `bar(done: I64, total: I64, width: I64) -> String` | 一条进度，例如 `[=====>    ]  52%`，往下取整。`done` 超出范围时当作 0 或全部；`total` 不是正数时算做完了 |
| `progress(label: String, done: I64, total: I64) -> String` | 就地更新的一行：回到行首，写上进度，擦掉后面剩下的。写到标准错误，只在是终端时写，做完以后再写一个换行 |
| `cells(s: String) -> I64` | 在终端里占几格：汉字、假名、表情占两格，附加符号不占格。按常用的范围算，不查完整的 Unicode 表 |
| `table(rows: List[List[String]]) -> String` | 一列列对齐的表格，按 `cells` 算宽度，列之间空两格，每行末尾有换行 |

测试用 `testing.FakeTerminal`（[testing.md](testing.md) 4.1）。
