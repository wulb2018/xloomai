# T3 测试范围：标准库（Claude，X 部分）

被测对象：标准库的 X 源码（`std/x/`）；读入和检查标准库模块（`compiler/sema`：`load.rs` 的 `load_std`、`stdlib.rs`、`resolve.rs`）；`native fn` 的语法和 X0164（`compiler/syntax`、`compiler/sema`）；调用原生函数的降级（`compiler/lower/src/expr.rs` 的 `native_call`）。
依据：[`spec/std.md`](../../spec/std.md) v0.1；[`spec/modules.md`](../../spec/modules.md) 2.2；[`spec/types.md`](../../spec/types.md) 1.5；[`spec/diagnostics.md`](../../spec/diagnostics.md) X0164；[`spec/xir.md`](../../spec/xir.md) 12.3、12.5。

分工：**C1–C3 归测试员 A（Gemini）**，**C4–C6 归测试员 B（Grok）**。用例放在 `tests/tester_x/cases/t3/<条目编号>-<主题>/` 下；端到端用 `x build` 加 `xhost --call`（只支持一个 `I64` 参数、返回 `I64` 的工具），或者 Rust 宿主。

要点：

- 原生函数（`@native.math_*`、`text_float_*`、`time_*_ns`）由 Codex 在 `std/native` 实现，已完成（018 回单，`6602770`），C6 可以测了；Codex 的补充范围见 `T3-std-codex.md`。
- 每个函数的细节以 `std/x/*.x` 里的文档注释为准。

---

| 条目 | 归 | 内容 |
|---|---|---|
| **C1** 读入与检查 | 测试员 A | `use std.math` / `std.text` / `std.collections` / `std.time`（包括 `as` 别名）后，名字照常检查：不存在的报 X0170，没有 `pub` 的（例如 `text.float_of`、`time.now_ns`、`text.char_of`）报 X0171，参数个数、名字、类型不对照常报错，结果类型照常推断（`text.parse_int(...)` 是 `Result[I64, text.NumErr]`，可以 `?`、`else`、`match`）；泛型函数（`math.max`、`collections.pair`）按实际类型推断；`Order` 约束不满足（例如 `math.max` 用在记录上）报错；`math.pi` 是 `F64` 常量；标准库的类型能写在签名里（`fn f(p: collections.Pair[I64, String])`、`time.Instant`）；`std.fs`、`std.json` 仍不检查名字；`use std.network` 之类报 X0160；只 `use` 不用照常报 X0162；包里的文件和单文件模块都能用标准库 |
| **C2** `native fn` | 测试员 A | 自己的代码里写 `native fn f(x: I64) -> I64` 报 X0164（`pub` 的也一样）；`native fn` 带函数体报 X0020；写成方法 `native fn (p: P) f()` 报 X0020；`native` 在别处仍是普通名字：`const native = 1`、`fn native() -> I64`、参数名 `native` 都不报错；没写 `fn` 的 `native x` 照常是语法错误 |
| **C3** 降级 | 测试员 A | 调用标准库里 X 写的函数时，函数被复制进单元（`@std.text.join`），泛型函数按实际类型各生成一份（`@std.math.max.I64_...`），被调用的函数里再调用的也复制进来；调用原生函数生成 `extern func @native.模块_函数`，签名按 std.md 第 2 节（`math.sqrt` 是 `(ptr, f64) -> (f64)`，第一个参数是 owner；`text` 的私有 `float_ok` 是 `(ptr, ptr) -> (i8)`）；`time.from_ns`、`time.to_ns`、`text.code` 不生成 `extern`；同一个原生函数调用几次只声明一次 `extern`；降级出来的单元通过 `x xir`；`--xir 0.1` 和默认的 0.2 都满足以上各条；`std.fs` 的函数仍报 X1101 |
| **C4** `std.text` 端到端 | 测试员 B | `parse_int`：普通正负数、`+` 号、`I64` 的最大值和最小值、刚好超出的两个值（`out_of_range`）、空串（`empty`）、只有符号、中间有空格或 `_`、全角数字（`invalid`）；`join`（空列表、一项、多项、空分隔符）；`repeat`（0、负数、多次）；`replace`（没有匹配、多处匹配、`old` 为空、替换成空串）；`find`（字节偏移，前面有中文时按字节算；没有时 `none`；空串 `some(0)`）；`lines`（`\r\n`、末尾有无换行、连续空行、空串）；`slice`（按字符，中文和 emoji 各算一个；越界、`start > end`）；`from_chars`；`code` / `from_code`（`0x10FFFF`、代理区、`0x110000`） |
| **C5** `std.collections`、`std.math` 的 X 部分 | 测试员 B | `pair`、`range`（空、负数区间）、`sum`（空列表是 0；溢出时线断掉）、`zip`（长度不同取短的）、`concat`（含空列表）；`math.min` / `max`（整数、小数、字符串，相等时返回 `a`）、`clamp`（在范围内、两端、超出；`lo > hi` 时线断掉） |
| **C6** 原生函数（等 Codex） | 测试员 B | 等需求单 018 的回单后测：`math.sqrt` 等各函数的普通值、NaN、无穷、`abs(-0.0)` 是 `0.0`；`parse_float` 接受和拒绝的写法（std.md 第 4 节：`1`、`-1.5`、`2.5e-3`、`1E10`、`inf`、`+inf`、`-inf`、`nan` 接受；`.5`、`5.`、`1e`、`Infinity`、`NaN`、`Inf`、`+nan`、`-nan`、空白、`_` 拒绝；`1e400` 是无穷）；`time.now()` 在合理范围、`since` 非负（时钟不被调整时）、`monotonic` 两次读数不减少；`unix_ms` |

## 答疑

（开发者在这里回复对用例的异议。）
