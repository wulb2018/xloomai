# X 的 agent 层

版本：v0.2 草案（2026-12-20，排期 M5）。v0.2 按 Codex 的评审（需求单 014 回单）改了：会编码成 `null` 的类型不能放进 `Option`；`Bytes` 的长度改用 `x-minBytes` / `x-maxBytes`；非字符串键的映射用 `prefixItems` 写出键和值；`Result` 和错误的并集也可以作参数。

本文规定模型怎样看到、调用一根线的工具：编译器从 `tool` 生成**工具说明**（第 1 节），模型给的参数和工具的结果按第 2 节编码成 JSON，参数的范围和长度限制按第 3 节检查，先出草稿的工具按第 4 节的流程提交。预算（`pay ... within`）见 [types.md](types.md) 8.3。

分工：编译器生成工具说明、在工具的入口检查参数的限制（Claude）；宿主读工具说明、在 JSON 和参数记录之间转换、管理许可（Codex）。

## 1　工具说明

`x tools <文件或目录>...` 检查源码，没有错误时把每根线的工具说明打印成一个 JSON 对象。`x build` 在有工具的线的镜像旁边另写一份 `单元名.tools.json`，内容是这根线的那一项（下面的 `strands` 数组的一个元素）。

镜像里记着这份文件全部字节的 SHA-256（xir.md 13.11），宿主织入、换线、装插件时用它核对说明和镜像是不是**同一次编译**产生的：

| 情况 | 模型能不能用这根线的工具 |
|---|---|
| 相同 | 能 |
| 不相同，哪怕只差换行 | 不能，宿主说明原因，重新运行 `x build` 就好 |
| 找不到或者读不了说明 | 不能，宿主说明原因 |
| 镜像里没有记（以前编译的，或者 `--xir 0.1`） | 能，但是核对不了，只按 `signature` 核对 |

不能用时，线照常织入，别的线通过接口调用它不受影响，也不会沿用旧版本的说明。这不是签名，不能证明镜像从哪里来：能同时改两个文件的人可以重新算一个摘要。

```json
{
  "strands": [
    {
      "strand": "photo_tools.relight.Relight",
      "version": 2,
      "description": "给画布提亮。\n\n模型先看预览，经许可才写回。",
      "tools": [
        {
          "name": "brighten",
          "description": "整体提亮。越亮的像素增加得越少，不会过曝。",
          "input_schema": {
            "type": "object",
            "properties": {
              "by": { "type": "integer", "minimum": 1, "maximum": 128, "description": "提亮多少级" }
            },
            "required": ["by"],
            "additionalProperties": false
          },
          "output_schema": { "...": "草稿的编码" },
          "preview": true,
          "effects": ["fire"],
          "signature": "(by: U8) -> Preview[acme_canvas.Snapshot[acme_canvas.Gray8]]"
        }
      ]
    }
  ]
}
```

| 字段 | 内容 |
|---|---|
| `strand` | 线的全名，与镜像的单元名相同（xir.md 3.4） |
| `version` | 线的主版本 |
| `description` | 线的文档注释。连续的 `///` 行用空格连起来（中文之间不加空格），空的 `///` 行分段，段之间是 `\n\n` |
| `tools` | 按声明的顺序。没有工具的线也列出来，`tools` 为空 |
| `name` | 工具名。几根线有同名工具时，由宿主决定给模型看的名字（例如加上线名） |
| `description` | 工具的文档注释，去掉 `参数名: 说明` 的行，拼接规则同上 |
| `input_schema` | 参数的 JSON Schema：一个对象，每个参数一个属性，参数的说明是属性的 `description`。编码见第 2 节，限制见第 3 节 |
| `output_schema` | 结果的 JSON Schema。返回 `Preview[T]` 的工具是草稿 `T` 的；没有返回值的工具是 `{"type": "null"}` |
| `preview` | 返回 `Preview[T]`：先出草稿，凭许可提交（第 4 节） |
| `effects` | `uses` 写的效应，按 `fire`、`pay`、`reweave` 的顺序；没有时为空数组。宿主可以据此决定要不要先问用户。`reweave` 表示这个工具会把自己或者别的线换成别的代码，或者装拆插件（types.md 8.6 到 8.8） |
| `signature` | 与 XIR 线头部 `tool` 行相同的签名文本（xir.md 第 6 节）：`(参数: 类型, ...) -> 类型`，类型是规范类型文本。镜像没有记摘要时，宿主只能用它核对说明和镜像是否对应 |

JSON Schema 只用这些关键字：`type`、`properties`、`required`、`additionalProperties`、`items`、`enum`、`const`、`anyOf`、`minimum`、`maximum`、`exclusiveMaximum`、`minLength`、`maxLength`、`minItems`、`maxItems`、`prefixItems`、`pattern`、`contentEncoding`、`description`，以及 X 自己的 `x-minBytes`、`x-maxBytes`（第 3 节）；类型递归时另用 `$defs` 和 `$ref`：`$defs` 只出现在 `input_schema` / `output_schema` 的顶层，键是类型的规范文本；递归的类型第一次出现时照常展开，里面再用到自己时写 `$ref`。

## 2　值的 JSON 编码

模型给的参数、工具的结果和草稿都按下表编码。宿主把参数解码成参数记录（xir.md 第 3 节的布局），把结果从返回槽编码出来。

| X 类型 | JSON | Schema |
|---|---|---|
| `Bool` | `true` / `false` | `{"type": "boolean"}` |
| `I8` … `I64`、`U8` … `U64` | 整数 | `{"type": "integer", "minimum": 类型的下限, "maximum": 类型的上限}`。64 位整数超出 ±(2^53−1) 时照样写成整数，宿主要精确解析 |
| `F32`、`F64` | 数 | `{"type": "number"}`。结果里的 NaN、正负无穷写成字符串 `"NaN"`、`"Infinity"`、`"-Infinity"`；参数里不能写 |
| `Char` | 只有一个字符的字符串 | `{"type": "string", "minLength": 1, "maxLength": 1}` |
| `String` | 字符串 | `{"type": "string"}` |
| `Bytes` | Base64（标准字母表，带填充） | `{"type": "string", "contentEncoding": "base64"}` |
| `Duration` | 整数紧跟单位的字符串，单位同源码（grammar.md 2.5）：`"8s"`、`"250ms"` | `{"type": "string", "pattern": "^[0-9]+(ns\|us\|ms\|s\|min\|h)$"}`。结果用能整除的最大单位 |
| `Tokens` | 整数 | `{"type": "integer", "minimum": 0}` |
| `Unit` | `null` | `{"type": "null"}` |
| `List[T]` | 数组 | `{"type": "array", "items": T}` |
| `Map[String, V]` | 对象 | `{"type": "object", "additionalProperties": V}` |
| `Map[K, V]`（`K` 不是 `String`） | `[键, 值]` 的数组 | `{"type": "array", "items": {"type": "array", "prefixItems": [K, V], "minItems": 2, "maxItems": 2}}` |
| `Option[T]` | `null` 或 `T` 的编码 | `{"anyOf": [T, {"type": "null"}]}`。作为参数或记录的字段时可以不写，等于 `none`。`T` 本身会编码成 `null` 时（`Unit`、`RangeErr`、`OverBudget`、`Option`，以及底层是它们的区分类型）分不清 `none` 和 `some`，不能编码 |
| 记录 | 对象，字段名作键 | `{"type": "object", "properties": ..., "required": [不是 Option 的字段], "additionalProperties": false}`，字段的文档注释是属性的 `description` |
| 选择 | 不带数据的分支写成分支名的字符串；带数据的分支写成 `{"分支名": {字段...}}` | 分支都不带数据、也都没有文档注释时 `{"type": "string", "enum": [...]}`；否则 `anyOf`，每个分支一项（`{"const": "分支名"}` 或只有一个属性的对象）。分支的文档注释是该项的 `description` |
| 区分类型 | 同底层类型 | 同底层类型 |
| `Result[T, E]` | `{"ok": T}` 或 `{"err": E}` | `anyOf` 两项 |
| 错误的并集 `A \| B` | `{"类型名": 值}`，类型名是规范类型文本 | `anyOf`，每个成员一项 |
| `RangeErr`、`OverBudget` | `null`（在并集里就是 `{"RangeErr": null}`） | `{"type": "null"}` |
| `Preview[T]` | 草稿 `T` 的编码 | 同 `T` |

接口、膜、线、函数（lambda），以及上面说的 `Option[Unit]`、`Option[Option[T]]` 这类不能编码；`std.json` 的 `Value` 也还不能用在工具里（std.md 9.2）。工具的参数和结果里出现这些类型时，`x tools` 和 `x build` 报 `X0409`（这样的工具模型无法调用）。参数和结果用同一张表：`Result`、错误的并集也可以作参数。`std.json` 的 `encode`、`decode` 也用这张表（std.md 第 9 节列出了解码时的几处不同）。

## 3　参数的限制

参数类型上的限制（types.md 1.3）写进 `input_schema`，包括里面各层的：泛型参数上的（`List[String len 1..=2]` 的元素、`Map` 的值、`Option` / `Result` 里面的类型）、记录字段和选择分支字段上的、区分类型的底层类型上的（`distinct Pct = U8 in 0..=100`）。结果类型上的限制不写进 `output_schema`。

| 限制 | Schema |
|---|---|
| 整数 `in a..=b` / `in a..b` | `minimum: a`，`maximum: b` / `maximum: b - 1` |
| 小数 `in a..=b` / `in a..b` | `minimum: a`，`maximum: b` / `exclusiveMaximum: b` |
| `String len a..=b` | `minLength`、`maxLength`，按字符（Unicode 标量值）计 |
| `List[T] len a..=b` | `minItems`、`maxItems` |
| `Bytes len a..=b` | 字节数（解码后）。JSON Schema 没有对应的关键字，写成 `x-minBytes: a`、`x-maxBytes: b`，给宿主校验；顶层参数另在说明的末尾写 `（长度 a..=b 字节）`，给模型看 |

检查分两处：

1. **宿主**按 `input_schema` 校验模型给的参数（包括记录、列表里面的限制），不合格时不调用工具，把原因还给模型；
2. **工具的入口**（`.entry`、`.draft`）在执行工具体之前再检查一遍顶层参数的限制，给不经过 JSON 的调用方（例如测试宿主）用：不满足时用 `host.report` 写明哪个参数、应在什么范围，然后 `cancel`（xir.md 7.1、7.5），工具体不执行。`.apply` 用的是草稿时的同一份参数，不再检查。

工具参数以外的地方（记录的字段、函数的参数）不满足限制时断线，在哪些地方检查见 types.md 1.3。

## 4　草稿、许可与提交

返回 `Preview[T]` 的工具（types.md 9.4）分三步执行：

1. **草稿**：宿主调用 `.draft`，得到草稿 `T`，按第 2 节编码给模型和用户看。宿主保留这次调用的临时主人和参数记录（xir.md 8.2），直到提交或放弃；
2. **许可**：用户或宿主的策略针对**这一份**草稿发出许可。许可只对这一份草稿有效，只能用一次；草稿被放弃（拒绝、超时、线被拆出或换线）后许可作废；
3. **提交**：宿主凭许可调用 `.apply`，传入同一份参数记录和草稿。草稿生成后外界可能变了，`apply` 自己检查冲突（例如 `write_if(rev: ...)`），失败时用 `?` 报告原因（xir.md 8.2），这次提交的效应全部撤销。

不提交的草稿由宿主放弃：释放它的临时主人，不调用 `.apply`。许可怎样发出、怎样记录由宿主决定，语言里没有对应的写法。

## 5　以后再定

- **说明放进镜像。** 现在说明是镜像旁边的文件，镜像里只记摘要（第 1 节），两个文件要一起复制。以后可以把原样的 JSON 也放进镜像，宿主优先读镜像里的，旧镜像仍读旁边的文件。
