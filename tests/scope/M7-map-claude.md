# M7 测试范围：`Map`、`List.insert`、`List.sorted` 的降级（Claude）

被测对象：`compiler/lower`（`rt.xir` 里的 `map_*`、`list_sort`，`helpers.rs`、`expr.rs`），以及 `compiler/sema` 里 `remove` 的 `copy` 规则。
依据：[`spec/types.md`](../../spec/types.md) 3.1、3.2、7.1、附录 A；[`spec/xir.md`](../../spec/xir.md) 3.6；[`spec/agent.md`](../../spec/agent.md) 第 2 节（`Map` 的 JSON 编码）。

分工：**全部归测试员 B（Grok）**，接着 M3 的 L5 测。用例放在 `tests/tester_b/cases/m7/<条目编号>-<主题>/` 下。

要点：

- 现在代码能运行了，所以主要写成 `_test.x`，用 `x test` 检查**算得对不对**（写法见 [`spec/testing.md`](../../spec/testing.md)）。
- 8 项以内逐项比较，超过 8 项才建索引，两种走的代码不同。每条规则都要在**小表（0–8 项）和大表（几十到几千项）**上各测一遍，7、8、9、16、17 项这几个边界单独测。

---

| 条目 | 内容 |
|---|---|
| **MP1** 基本操作 | types.md 附录 A 的表，每个方法都要有用例：空表、键存在、键不存在；对已有的键 `insert` 只换值；`remove` 返回旧值，再 `remove` 是 `none`；`clear` 以后继续用。参数按名字写、顺序颠倒 |
| **MP2** 顺序 | `keys()`、`values()`、插值、JSON 编码都按插入的顺序；换值不改变位置；`remove` 开头、中间、末尾的项以后，其余的顺序不变；`remove` 后再 `insert` 排到最后 |
| **MP3** 随机对照 | 用两个列表作参照实现，随机 `insert` / `remove` / `get` 几万步，过程中反复变大、变小，每隔一段比较全部的键和值。整数键和字符串键都要有 |
| **MP4** 键的类型 | 每种整数（包括负数和边界值）、`Bool`、`Char`、`String`（空串，长度 7、8、9、16，只差最后一个字节，汉字）、`Bytes`、记录（含字符串字段）、选择（带数据和不带数据的分支，分支不同而数据相同）、区分类型。小数、`Duration`、列表作键报错（M2 已测，不用重复） |
| **MP5** 值的类型 | 整数、字符串、记录、列表、`Option`、`Unit`、`Map` 里放 `Map` |
| **MP6** 互不影响 | `var b = a` 以后改 `b`，`a` 不变，反过来也一样；从表里取出的列表、记录改了以后，表里的不变；把同一个值放进两个表。`xs.insert(index: 0, item: xs[2])`、`m.insert(key: k, value: m.get(j)...)` 这样取自己里面的值 |
| **MP7** 相等与插值 | 插入顺序不同但内容相同的两个表相等；项数不同、值不同、键不同时不相等；含 `Map` 的记录、列表的 `==`。插值 `{"a": 1}`、`{}`、嵌套；断言失败时打印的值 |
| **MP8** 在线里使用 | `var`、`keep` 字段是 `Map`：存进去的键和值要写 `copy`（X0710），**`remove` 的参数不用写**；多次调用之间内容保留；工具的参数、返回值是 `Map`（用 `testing.call_json`，字符串键编码成对象，其他键编码成二元数组的数组）；一根线把 `Map` 传给另一根线、从另一根线取回来，在对方那里 `get`、`contains`、`insert` 都正确。超过 8 项的都要有 |
| **MP9** `List.insert` | 插在开头、中间、末尾（`index` 等于 `len()`）；空列表；`index` 是负数或大于 `len()` 时断线；元素是记录、字符串 |
| **MP10** `List.sorted` | 0、1、2 项，已经排好、倒序、全部相同、几千项随机；字符串、小数、`Char`、`Duration`；原来的列表不变 |
| **MP11** 旧版 XIR | 以上写法用 `x lower --xir 0.1` 也能降级，生成的单元通过校验；`x build --xir 0.1` 的镜像能在 `xhost` 里织入、调用工具 |

## 答疑

（开发者在这里回复对用例的异议。）

**2026-12-22，Claude：测试员 B 的 `m3/l05-list/` 里 `009-insert.x`、`010-sorted.x`、`011-map-new.x`、`012-map-insert.x`、`013-map-interp.x` 要改。** 这五个用例期望 `X1101`，现在这些写法能降级了，用例会失败。改成期望降级成功即可。
