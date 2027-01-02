# 11　速查

## 命令

| 命令 | 作用 |
|---|---|
| `x doctor [--json]` | [检查安装](../../spec/support.md)，只看同目录 xhost 和 xtest 的目标头。未执行，仍要核对来源与版本。Linux 另查[必需动态库和弱引用](../../spec/support.md#3-如何判断现成包能否运行) |
| `x new 目录` | 建一个新项目 |
| `x run 目录 工具 名字=值` | 编译并调用一次工具，打印结果。不写工具就一直开着，一行一个命令。`--yes` 直接同意要点头的事，`--json` 原样打印结果，`--keep-tool "工具 名字=值"` 让一个工具常驻，下面写在线前面的放行选项都能加。退出码：0 做成了，1 失败，2 命令写错了 |
| `x run 目录 -- 参数...` | 运行 `x.pack` 里有 `start` 的[命令行程序](14-system.md#写一个命令行程序)，`--` 后面的都交给它，退出码由它定 |
| `x check 目录` | 检查，列出错误和警告。加 `--fix` 先把能直接改的改进文件，再列出剩下的 |
| `x fmt 目录` | 排整齐。加 `--check` 只列出不整齐的文件 |
| `x test 目录` | 运行测试。`-k 文字` 只运行名字里有这段文字的，`--update` 更新工具说明的快照，`--timeout 秒` 改一个测试的时限，`--json` 给脚本用 |
| `x build 目录 --out build` | 编译，每根线一个 `.xs`。`--locked` 不改 `x.lock`，`--offline` 不联网，`--update` 重新选 git 包的版本 |
| `x build 目录 --exe 文件` | 在 Windows 上把有 `start` 的包做成独立程序，放行选项在编译时写定 |
| `x native 文件.x --target 目标` | [受信系统目标](../../spec/native.md)单独检查布局和资源生存期，输出操作序列。x86_64-unknown-none 默认无堆，加 `--allocator caller` 使用外部分配器合同。不会执行或放行 |
| `x abi 声明.json --target x86_64-pc-windows-msvc` | 计算 C 布局。格式 2 另校验有序函数原型。加 `--emit x` 生成 X 记录和 NativeApi 接口声明，`--emit c-check` 生成 C11 断言，`--emit c-header` 生成独立 C11 头。Linux 目标为 `x86_64-unknown-linux-gnu`。见[双端示例](../../spec/c-abi.md) |
| `x tools 目录` | 打印给大模型看的工具说明 |
| `x lsp` | 语言服务器，由编辑器启动 |
| `x parse`、`x lower`、`x xir`、`x cases` | 看语法树和中间表示、跑用例。开发 X 自己时用 |
| `xhost 选项 线.xs ... 操作` | 运行编译好的线。放行的选项写在线的前面，操作写在后面 |
| `xhost key set 名字 --to 地址` | 存一个 key，只会发给这个地址。`key list` 列出，`key remove` 删除，`--group 组名` 用另一组 |

`xhost` 常用的选项和操作。线按先后编号，从 1 开始：

| 写在前面的 | 作用 |
|---|---|
| `--allow-net 主机:端口` | 放行能连的地址 |
| `--allow-key 线全名=名字` | 放行这根线用这个 key |
| `--key-group 组名` | 从另一组里找 key |
| `--allow-read 线全名.键=文件夹`、`--allow-write …` | 放行一个文件夹，只能看、能看也能改 |
| `--allow-program 线全名.键=程序的完整路径` | 放行一个程序 |
| `--allow-reweave 目录` | 允许线换成这个目录里的新版本 |
| `--allow-insert 线全名=目录` | 允许这根线装这个目录里的插件 |
| `--allow-manage 线全名.键=目录` | 允许一根线把它依赖的线换成这个目录里的新版本 |
| `--allow-project 线全名.键=项目目录` | 允许一根线改这个项目的源码，并检查、测试、编译 |
| `--state 目录` | 把 `keep` 存在这里，下次接着用 |
| `--versions 文件` | 记下换过的版本、装过的插件，下次接着用 |
| `--listen 原地址=地址` | 换一个监听地址 |
| `--wait-ms 毫秒` | 调用前最多等线启动多久 |
| `--rpc-loopback` | 跨机器的接口在本机试用，不加密 |
| `--control` | 由别的程序控制，一行一个 JSON，见[宿主说明](../../runtime/README.md) |

| 写在后面的 | 作用 |
|---|---|
| `--call-json '编号.工具={参数}'` | 调用一个工具 |
| `--tools`、`--tools-json` | 列出能调用的工具 |
| `--approve 草稿号`、`--discard 草稿号` | 同意、放弃一份草稿 |
| `--replace 编号 新的.xs` | 换成新版本 |
| `--keep-tool 编号.工具` | 让一个工具常驻 |
| `--remove 编号` | 拆出一根线 |
| `--serve`、`--serve-ms 毫秒` | 一直运行，运行一段时间 |
| `--rpc-export 编号.键=地址`、`--rpc-connect 编号.键=地址` | 把接口开放给别的机器，用别的机器上的接口，见[第 13 章](13-packages.md) |

## 关键字

这些词有专门的含义，不能当名字：

| 用在 | 关键字 |
|---|---|
| 定义 | `const` `var` `set` `fn` `record` `choice` `distinct` `interface` `strand` `membrane` `pub` `use` `as` |
| 流程 | `if` `else` `for` `in` `while` `break` `continue` `return` `match` |
| 判断 | `and` `or` `not` `true` `false` |
| 线 | `need` `give` `optional` `keep` `migrate` `from` `weave` `unweave` `reweave` `during` `provide` `tool` `self` `view` |
| 副作用 | `act` `forward` `backward` `do` `undo` `commutes` `fire` `compensate` `after` `pay` `within` `uses` `trial` `require` `otherwise` `draft` `apply` |
| 并发 | `wait` `hold` `together` |
| 测试 | `test` `expect` |

## 运算

| 写法 | 说明 |
|---|---|
| `+` `-` | 加减。文字不能用 `+` |
| `*` `/` `%` | 乘、除、余数。和加减混用要加括号 |
| `&` `\|` `^` `~` `<<` `>>` | 按位与、或、异或、取反，左移、右移。混用要加括号 |
| `==` `!=` `<` `<=` `>` `>=` | 比较，不能连写 |
| `and` `or` `not` | 并且、或者、不是。`and` 和 `or` 混用要加括号 |
| `x?` | 失败就传出去 |
| `const a = x else { ... }` | 没有、失败时离开。`Result` 可以写 `else \|e\|` |
| `膜.字段 <~ 值` | 压上一个值，拆出时恢复 |
| `0..10`、`1..=10` | 范围，不含、含最后一个 |

`match` 里的模式：

| 写法 | 匹配 |
|---|---|
| `_`、`名字` | 随便什么；后一种取个名字来用 |
| `3`、`"yes"`、`'x'`、`true` | 这一个值 |
| `1..10`、`'a'..='z'` | 一段整数、字符 |
| `some(v)`、`circle(r)` | 选择的一种情况和里面的数据 |
| `Point { x: 0, y, .. }` | 记录的字段。`..` 表示不管其他字段 |
| `[a, b]`、`[first, ..rest]` | 列表的各项。`..` 表示其余的项 |
| `甲 \| 乙` | 任意一种 |
| `模式 if 条件` | 条件也成立时 |

## 预置的函数

| 写法 | 作用 |
|---|---|
| `log(文字)` | 写日志 |
| `fail(原因)` | 断线，用于程序写错了的情况 |
| `copy(值)` | 复制一份，存进状态时用 |
| `some(x)`、`none`、`ok(x)`、`err(e)` | 构造 `Option`、`Result` |
| `widen(x)`、`narrow[类型](x)` | 转换数字 |
| `wrap_to[类型](x)` | 整数只留低位 |
| `round(x)`、`floor(x)`、`ceil(x)`、`trunc(x)` | 小数取整，得到 `Result` |

## 内置方法

标 * 的会修改它自己。

| 类型 | 方法 |
|---|---|
| 整数 | `pow` `abs` `checked_add` `checked_sub` `checked_mul` `wrapping_add` `wrapping_sub` `wrapping_mul` `count_ones` `leading_zeros` `trailing_zeros` `rotate_left` `rotate_right` |
| 列表 | `len` `is_empty` `get` `first` `last` `contains` `map` `flat_map` `filter` `filter_map` `partition` `any` `all` `find` `position` `count` `take` `skip` `slice` `chunks` `windows` `unique` `enumerate` `binary_search` `reversed` `sorted` `sorted_by` `sorted_with` `min` `max` `min_by` `max_by` `sum` `group_by` `fold` `push`* `pop`* `insert`* `remove`* `extend`* `swap`* `clear`* |
| 表 | `len` `is_empty` `get` `contains` `keys` `values` `entries` `map_values` `insert`* `update`* `remove`* `clear`* |
| 文字 | `len`（字节数） `is_empty` `chars` `bytes` `split` `contains` `starts_with` `ends_with` `trim` `trim_start` `trim_end` `upper` `lower` |
| 字节 | `len` `is_empty` `get` `slice` `find` `list`；用 `Bytes.of(列表)`、`Bytes.join(几段)`、`文字.bytes()` 得到 |
| `Option` | `is_some` `is_none` `unwrap_or` `map` `and_then` `ok_or` |
| `Result` | `is_ok` `is_err` `unwrap_or` `map` `and_then` `map_err` `ok` `err` |

`set m[k] = v` 新增或替换一项。读 `m[k]` 时键必须存在，不确定就用 `m.get(k)`。`lists[name].push(3)` 直接修改已有的列表，嵌套赋值时只有最后一层的键可以是新的。`update` 把旧值交给函数，键不在时用 `start` 计算。

## 标准库

用之前写 `use std.名字`。

| 模块 | 有什么 |
|---|---|
| `std.math` | `pi` `e` `sqrt` `pow` `exp` `ln` `log10` `sin` `cos` `tan` `atan2` `abs` `min` `max` `clamp` `round_to` `floor_to` `ceil_to` `trunc_to` `is_nan` `is_infinite` `to_bits` `from_bits`；整数的上下限 `min_i8` `max_i8` `max_u8` `min_i16` `max_i16` `max_u16` `min_i32` `max_i32` `max_u32` `min_i64` `max_i64` `max_u64` |
| `std.bigint` | 多大都放得下的整数：`of` `parse`；`BigInt` 的 `add` `sub` `mul` `div` `rem` `div_rem` `neg` `abs` `pow` `pow_mod` `gcd` `compare` `is_zero` `to_i64` `text` |
| `std.decimal` | 没有误差的小数，算钱用：`of` `parse` `of_float` `make`；`Decimal` 的 `add` `sub` `mul` `div` `round` `round_even` `trunc` `neg` `abs` `compare` `is_zero` `is_negative` `to_i64` `to_float` `text` `fixed` |
| `std.text` | `join` `repeat` `replace` `find` `rfind` `split_once` `strip_prefix` `strip_suffix` `lines` `words` `wrap_lines` `slice` `title` `reverse` `from_chars` `parse_int` `parse_float` `parse_base` `to_base` `hex` `code` `from_code` `decode` `decode_lossy` `fixed` `thousands` `pad_left` `pad_right` `is_letter` `is_digit` `is_space` `is_upper` `is_lower` `graphemes` `nfc` `nfd` `nfkc` `nfkd` |
| `std.collections` | `pair` `to_map` `range` `sum` `zip` `concat`；`enumerate`、`entries`、`partition` 得到的记录 `Indexed`、`Entry`、`Partition` |
| `std.time` | `now` `since` `unix_ms` `monotonic` `from_ns` `to_ns` `deadline` |
| `std.date` | `now` `of` `from_instant` `parse` `parse_as` `parse_instant` `iso` `days_in_month`；时区 `Zone`；日期 `DateTime` 的 `format` `at` `weekday` `add_days` `add_months` `add` `days_until` `is_before` `to_instant` |
| `std.random` | `seeded` `system_seed`；生成器 `Random` 的 `int` `float` `pick` `shuffle` |
| `std.encode` | `base64` `base64_url` `from_base64` `hex` `from_hex` `percent` `from_percent` |
| `std.hash` | `sha256` `hmac_sha256` |
| `std.args` | 读命令行参数，自动写帮助：`flag` `value` `number` `input` `command` |
| `std.cli` | 终端 `Terminal`，颜色 `paint` 和 `Style`，进度 `bar` `progress`，表格 `table`，占几格 `cells` |
| `std.csv` | `parse` `parse_table` `write` `write_table` |
| `std.io` | `cursor` 创建内存游标 `Cursor`，定位方式 `SeekFrom`，错误 `IoErr`。`buffer` 创建有界缓冲 `Buffer`，错误 `BufferErr`。可读取、定位或分块收发字节 |
| `std.ipc` | 本地消息与映射，`frame_length` 看一条消息有多长，见[接口说明](../../spec/std.md#23stdipc) |
| `std.release` | `locate` 查找目标工具，[离线清单](../../spec/std.md#30stdrelease) 约束依赖和预算。单文件应用用 `member_path` 检查路径、`member` 生成成员记录、`checksum` 校验分块、`trailer` 生成清单尾部。见[双端构建](../../ide/desktop/bundle/README.md) |
| `std.slots` | [应用双槽升级](../../spec/std.md#31stdslots) 和 [安装示例](../../spec/examples/installer.x) |
| `std.admin` | [系统管理](../../spec/std.md#32stdadmin) 和 [资源查看器](../../spec/examples/service_monitor.x) |
| `std.devices` | [设备与电源](../../spec/std.md#33stddevices) 和 [外设示例](../../spec/examples/peripherals.x) |
| `std.graphics` | [图形与计算](../../spec/std.md#34stdgraphics) 和 [经纬场景](../../spec/examples/orbit.x) |
| `std.media` | [媒体接口](../../spec/std.md#29stdmedia)、[单页预览](../../spec/examples/viewer.x)和[独立 PDF 阅读器](../../spec/examples/read_pdf.x)。在调用者已核准路径后用 `PdfRequest.command()` 生成请求，运行受信解码程序，再用原请求的 `read_output` 核对结果 |
| `std.voice` | `select` 选设备，`usable` 检查片段，`begin` 启动[听写策略](../../spec/std.md#28stdvoice)，见[听写示例](../../spec/examples/dictation.x) |
| `std.vault` | [身份与凭据](../../spec/std.md#27stdvault) 提供受限引用、受控变更和恢复决策，见[配置示例](../../spec/examples/profile.x) |
| `std.web` | `connect` 只为本地应用主文档建立通道，见[双窗便签](../../spec/examples/pages/pages.x)与[消息合同](../../spec/std.md#26stdweb) |
| `std.gui` | `editor` 创建独立编辑状态，原生控件、主题、选区与多窗口输入，见[双窗口示例](../../spec/examples/notebook.x)与[事件规则](../../spec/std.md#25stdgui) |
| `std.jobs` | 单实例任务、恢复和定时补跑，见[调度规则](../../spec/std.md#24stdjobs) |
| `std.os` | `wide` 创建 Windows `OsString`。用 `strict` 严格转文本、`display` 展示、`path` 取分量、`relative_to` 相对化。`parent`、`file_name`、`file_stem`、`extension` 和 `join` 返回可选原值。`join_paths` 和 `split_paths` 按平台处理路径列表，拼接失败返回 `PathListError`。`Environment` 只读取授权快照，见[第 19 节](../../spec/std.md#19stdos) |
| `std.window` | `begin` 用 `WindowId` 和 `Size` 创建 `View`。`receive` 处理输入，`TextFrame` 限定只读预览。真实窗口依赖 `Desktop`，见[窗口规则](../../spec/std.md#20stdwindow) |
| `std.system` | `Folder` 返回文件错误 `SystemErr`。`Readers` 使用 `ReaderId` 读取 `ReadChunk`。`Program` 分开报告 `ProcessOutput` 与 `ProcessFailure`。用 `from_cursor`、`from_buffer`、`from_fs`、`from_process` 转换已有错误。`Events` 通过 `ChannelId`、`GroupId` 和 `WaitId` 选择消息，领取一次 `WaitEnd`，见[规则与示例](../../spec/std.md#185events1)。`remaining_bytes` 计算已知差额，`wait_for_ready` 提示等待，`confirmed_not_started` 核对启动失败。三者都不重试 |
| `std.json` | `decode` `decode_strict` `encode` `pretty` `parse` `get` `to_value` `from_value` |
| `std.net` | `Http` `Handler` `Request` `Response` `default_timeout`；边收边读 `Live` `Opened` `EventReader` `Event`；WebSocket `Socket` `Message` |
| `std.testing` | `call_json` `remove`、假的提供方 `FakeFolder` `FakeSystemFolder` `FakeProgram` `FakeSystemProgram` `FakeHttp` `FakeLive` `FakeEvents` `FakeTerminal` |
| `std.upgrade` | `Refused` `last_failure` `inserted` |
| `std.project` | `Project` `Change` `has_errors` |
| `std.fs` | `Folder` `Entry` `FsErr` `join` |
| `std.process` | `Program` `Call` `Output` `ProcessErr` |

`std.fs`、`std.process` 用来读写用户放行的文件夹、运行用户放行的程序，写法见[文件](12-files.md)。

表里有的模块带着接口，例如窗口、终端、设备。`x run` 没有全部自带，哪些能直接用见[第 14 章](14-system.md)。模块里的普通函数都能直接用。

```x
use std.json
use std.math
use std.text
use std.time

/// 一个人。
record Person {
    name: String
    age: Option[I64]
}

fn demo() -> String {
    const names = text.join(parts: ["甲", "乙"], sep: "、")
    const longer = text.replace(s: names, old: "甲", new: "丙")
    const n = math.max(a: 3, b: 8)
    const started = time.now()
    const spent = time.since(started)
    const body = json.encode(Person { name: names, age: some(n) })
    const back = json.decode[Person](body)
    return "\{longer} \{spent} \{body} \{back.is_ok()}"
}
```

日期和金额常这样写：

```x
use std.date
use std.text

fn receipt(price: F64) -> String {
    const today = date.now(date.Zone.local)
    const due = today.add_days(30).format("YYYY年M月D日")
    const money = text.thousands(text.fixed(x: price, digits: 2))
    return "请在 \{due} 前付 \{money} 元"
}
```

抽签和读表格：

```x
use std.csv
use std.random

/// 从名单里抽一个人。名单是 CSV 文件的内容，有一列叫“姓名”。
fn draw(file: String) -> Result[String, csv.CsvErr] {
    var r = random.seeded(random.system_seed())
    const people = csv.parse_table(file)?
    const names = people.map(|p| p.get("姓名").unwrap_or(""))
    return ok(r.pick(names).unwrap_or("名单是空的"))
}
```

同一个种子抽出来的结果一样。上面用系统给的种子，所以每次不同；在测试里，系统给的种子是固定的。

如果一段二进制数据最后四个字节保存了编号，可以从末尾向前定位，再准确读四个字节。

```x
use std.io

fn trailer(data: Bytes) -> Result[Bytes, io.IoErr] {
    var r = io.cursor(data)
    r.seek(io.SeekFrom.end(-4))?
    return r.read_exact(4)
}
```

`r.position` 从 0 开始，按字节计。输入不到四字节时，上例定位失败。`read` 允许少读，`read_exact` 读不满时返回错误并保留原位置。游标只能处理已有的字节，打开文件仍需获得文件夹权限。

数据分多次到达时，用 `io.buffer` 暂存还没读完的部分。下面从两块数据中取第一行。即使换行符或一个汉字被分到两块里，也能一起读出来。

```x
use std.io

fn first_line(a: Bytes, b: Bytes) -> Result[Option[String], io.BufferErr] {
    var input = io.buffer(4096)?
    input.write_all(a)?
    input.write_all(b)?
    input.finish()
    return input.read_line()
}
```

这里两块合计最多 4096 字节。持续到达的数据可以边写边读。`write` 返回实际写入量，只重试未写进去的部分。`write_all` 要么全部写入，要么保留原样。读到 `would_block` 表示还需要输入，确认输入结束再调用 `finish`。空行返回 `some("")`，结束且读空才是 `none`。完整示例见[分块读取](../../spec/examples/byte_stream.x)。

每个函数的参数和细节，见 [规范的标准库一章](../../spec/std.md)。

## 常见错误

| 编号 | 意思 | 怎么改 |
|---|---|---|
| X0001 | 代码里有中文标点 | 换成英文的 |
| X0012 | 大括号和缩进对不上 | 看它说的那一行，通常少了一个 `}` |
| X0020 | 语法不对 | 常见的是一行写了两件事，或者用关键字当了名字 |
| X0102 | 修改没写 `set` | 加上 `set` |
| X0170 | 没有这个名字 | 检查拼写；另一个模块的要先 `use` |
| X0173 | 重名 | 换一个名字 |
| X0174 | 定义了没用 | 删掉 |
| X0201 | 没写参数名 | 写成 `f(a: 1, b: 2)` |
| X0301 | 混用了运算 | 加括号 |
| X0321 | 数字装不下这个类型 | 换大一点的类型 |
| X0310 | `match` 漏了情况 | 补上，或者加 `_ =>` |
| X0312 | `match` 有一行轮不到（警告） | 删掉，或者挪到更宽的那一行前面 |
| X0313 | `\|` 两边绑定的名字不一样 | 改成一样，用不到的写 `_` |
| X0314 | 模式里没写全字段，或者范围是空的 | 末尾加 `..`；小的写在前面 |
| X0320 | 类型不对 | 看它说需要什么、写的是什么 |
| X0353 | 没有处理可能的失败 | 用 `?`、`match` 或 `else` |
| X0411 | 撤不回的操作没写 `fire` | 写 `fire ... compensate ...` |
| X0420、X0421 | 花钱的操作没写 `pay` 或 `within` | 写 `pay ... within 2000tok, 8s` |
| X0440 | 可撤销的操作没写 `do` | 写 `do` |
| X0441 | 签名里没写会有什么后果 | 加上 `uses fire`、`uses pay` 或 `uses reweave` |
| X0442 | 这里不能写有后果的操作 | 挪到工具里，见[第 6 章](06-effects.md) |
| X0450 | 接口的函数没写全，或者签名不一样 | 照接口抄 |
| X0460 | 等待以后用了旧的值（警告） | 等待以后重新读 |
| X0151 | 依赖的包找不到，或者版本不对 | git 上的包先运行一次 `x build` |
| X0409 | 工具的参数或结果变不成 JSON | 去掉接口、`json.Value`、`Option[Option[T]]` |
| X0480 | 没有网络权限 | 在 `x.pack` 里写 `allow net` |
| X0710 | 存进状态没写 `copy` | 写 `copy(...)` |
| X0713 | `resource` 的来源或解包方式不对 | 从 `files.open(path)?`、`live.open(req)?`、`fire live.open_send(req)?` 或 `fire feed.connect(req)?` 直接取得 |
| X0714 | 连接交给了别的依赖或被当作普通值 | 把编号直接交给原依赖，只保存取出的普通数据 |
| X0715 | 资源可能已关闭 | 把读取放在关闭前，检查分支和下一轮循环 |
| X0716 | 资源接口的成员不合要求 | 对照[自定义资源](../../spec/examples/resource_provider.x)检查 open、close 和首个参数 id |
| X0901 | 缺说明 | 在上一行写 `/// ...` |

全部编号见 [诊断说明](../../spec/diagnostics.md)。
