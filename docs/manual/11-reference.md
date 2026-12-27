# 11　速查

## 命令

| 命令 | 作用 |
|---|---|
| `x doctor [--json]` | [检查安装](../../spec/support.md)，只看同目录 xhost 和 xtest 的目标头。未执行，仍要核对来源与版本。Linux 另查[必需动态库和弱引用](../../spec/support.md#3-如何判断现成包能否运行) |
| `x new 目录` | 建一个新项目 |
| `x run 目录 工具 名字=值` | 编译并调用一次工具，打印结果。不写工具就一直开着，一行一个命令。`--yes` 直接同意要点头的事，`--json` 原样打印结果，`--keep-tool "工具 名字=值"` 让一个工具常驻，下面写在线前面的选项都能加 |
| `x check 目录` | 检查，列出错误和警告。加 `--fix` 先把能直接改的改进文件，再列出剩下的 |
| `x fmt 目录` | 排整齐。加 `--check` 只列出不整齐的文件 |
| `x test 目录` | 运行测试。`-k 文字` 只运行名字里有这段文字的，`--update` 更新工具说明的快照 |
| `x build 目录 --out build` | 编译，每根线一个 `.xs` |
| `x native 文件.x --target 目标` | [受信系统目标](../../spec/native.md)单独检查布局和资源生存期，输出操作序列。x86_64-unknown-none 默认无堆，加 `--allocator caller` 使用外部分配器合同。不会执行或放行 |
| `x abi 声明.json --target x86_64-pc-windows-msvc` | 计算 C 布局。格式 2 另校验有序函数原型。加 `--emit x` 生成 X 记录和 NativeApi 接口声明，`--emit c-check` 生成 C11 断言，`--emit c-header` 生成独立 C11 头。Linux 目标为 `x86_64-unknown-linux-gnu`。见[双端示例](../../spec/c-abi.md) |
| `x tools 目录` | 打印给大模型看的工具说明 |
| `xhost 选项 线.xs ... 操作` | 运行编译好的线。放行的选项写在线的前面，操作写在后面 |
| `xhost key set 名字 --to 地址` | 存一个 key，只会发给这个地址。`key list` 列出，`key remove` 删除 |

`xhost` 常用的选项和操作。线按先后编号，从 1 开始：

| 写在前面的 | 作用 |
|---|---|
| `--allow-net 主机:端口` | 放行能连的地址 |
| `--allow-key 线全名=名字` | 放行这根线用这个 key |
| `--allow-reweave 目录` | 允许线换成这个目录里的新版本 |
| `--allow-insert 线全名=目录` | 允许这根线装这个目录里的插件 |
| `--allow-manage 线全名.键=目录` | 允许一根线把它依赖的线换成这个目录里的新版本 |
| `--allow-project 线全名.键=项目目录` | 允许一根线改这个项目的源码，并检查、测试、编译 |

| 写在后面的 | 作用 |
|---|---|
| `--call-json '编号.工具={参数}'` | 调用一个工具 |
| `--approve 草稿号`、`--discard 草稿号` | 同意、放弃一份草稿 |
| `--replace 编号 新的.xs` | 换成新版本 |
| `--keep-tool 编号.工具` | 让一个工具常驻 |
| `--serve` | 一直运行 |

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
| `==` `!=` `<` `<=` `>` `>=` | 比较，不能连写 |
| `and` `or` `not` | 并且、或者、不是。`and` 和 `or` 混用要加括号 |
| `x?` | 失败就传出去 |
| `0..10`、`1..=10` | 范围，不含、含最后一个 |

## 预置的函数

| 写法 | 作用 |
|---|---|
| `log(文字)` | 写日志 |
| `fail(原因)` | 断线，用于程序写错了的情况 |
| `copy(值)` | 复制一份，存进状态时用 |
| `some(x)`、`none`、`ok(x)`、`err(e)` | 构造 `Option`、`Result` |
| `widen(x)`、`narrow[类型](x)` | 转换数字 |
| `round(x)`、`floor(x)`、`ceil(x)`、`trunc(x)` | 小数取整，得到 `Result` |

## 内置方法

标 * 的会修改它自己。

| 类型 | 方法 |
|---|---|
| 列表 | `len` `is_empty` `get` `first` `last` `contains` `map` `flat_map` `filter` `any` `all` `find` `position` `count` `take` `skip` `reversed` `sorted` `sorted_by` `min` `max` `min_by` `max_by` `sum` `group_by` `fold` `push`* `pop`* `insert`* `remove`* `clear`* |
| 表 | `len` `is_empty` `get` `contains` `keys` `values` `insert`* `remove`* `clear`* |
| 文字 | `len`（字节数） `is_empty` `chars` `bytes` `split` `contains` `starts_with` `ends_with` `trim` `upper` `lower` |
| 字节 | `len` `is_empty` `get` `slice` `find` `list`；用 `Bytes.of(列表)`、`Bytes.join(几段)`、`文字.bytes()` 得到 |
| `Option` | `is_some` `is_none` `unwrap_or` |
| `Result` | `is_ok` `is_err` `unwrap_or` |

## 标准库

用之前写 `use std.名字`。

| 模块 | 有什么 |
|---|---|
| `std.math` | `pi` `e` `sqrt` `pow` `exp` `ln` `log10` `sin` `cos` `tan` `atan2` `abs` `min` `max` `clamp` `round_to` `floor_to` `ceil_to` `trunc_to` |
| `std.text` | `join` `repeat` `replace` `find` `lines` `slice` `from_chars` `parse_int` `parse_float` `code` `from_code` `decode` `decode_lossy` `fixed` `thousands` `pad_left` `pad_right` |
| `std.collections` | `pair` `range` `sum` `zip` `concat` |
| `std.time` | `now` `since` `unix_ms` `monotonic` `from_ns` `to_ns` |
| `std.date` | `now` `of` `from_instant` `parse` `parse_as` `parse_instant` `iso` `days_in_month`；时区 `Zone`；日期 `DateTime` 的 `format` `at` `weekday` `add_days` `add_months` `add` `days_until` `is_before` `to_instant` |
| `std.random` | `seeded` `system_seed`；生成器 `Random` 的 `int` `float` `pick` `shuffle` |
| `std.encode` | `base64` `base64_url` `from_base64` `hex` `from_hex` `percent` `from_percent` |
| `std.hash` | `sha256` `hmac_sha256` |
| `std.csv` | `parse` `parse_table` `write` `write_table` |
| `std.io` | `cursor` 创建内存游标 `Cursor`，定位方式 `SeekFrom`，错误 `IoErr`。`buffer` 创建有界缓冲 `Buffer`，错误 `BufferErr`。可读取、定位或分块收发字节 |
| `std.ipc` | 本地消息与映射，见[接口说明](../../spec/std.md#23stdipc) |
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
| `std.testing` | `call_json` `remove`、假的提供方 `FakeFolder` `FakeSystemFolder` `FakeProgram` `FakeSystemProgram` `FakeHttp` `FakeLive` `FakeEvents` |
| `std.upgrade` | `Refused` `last_failure` `inserted` |
| `std.project` | `Project` `Change` `has_errors` |
| `std.fs` | `Folder` `Entry` `FsErr` `join` |
| `std.process` | `Program` `Call` `Output` `ProcessErr` |

`std.fs`、`std.process` 用来读写用户放行的文件夹、运行用户放行的程序，写法见[文件](12-files.md)。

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

### 分清还剩多少和已经读了多少

读取四字节标记时，如果只剩两字节，`read_exact` 会保留这两字节。用 `system.from_cursor` 可以让上层按错误类别处理，不用解析显示文字。

```x
use std.io
use std.system

fn read_tag(data: Bytes) -> Result[Bytes, system.SystemErr] {
    var input = io.cursor(data)
    const tag = input.read_exact(4) else |error| {
        return err(system.from_cursor(operation: "header.tag", error: error))
    }
    return ok(tag)
}
```

传入 `"AB".bytes()` 时，`kind` 是 `unexpected_eof`，可读量为 2，`progress` 记录请求 4、完成 0。这个操作只读内存，因此 `raw` 是 `absent`。文件和程序的旧错误没有记录原始码，转换后为 `not_recorded`。不要把这两种情况都记成错误码 0。

操作名用固定的短名称。转换会丢弃旧错误里的路径和原因文本，但会保留传入的操作名。`retry` 只给出建议，无法确定写入量时不要重发整段数据。可运行示例见[解析报文头](../../spec/examples/system_errors.x)。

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
| X0310 | `match` 漏了情况 | 补上，或者加 `_ =>` |
| X0320 | 类型不对 | 看它说需要什么、写的是什么 |
| X0353 | 没有处理可能的失败 | 用 `?`、`match` 或 `else` |
| X0411 | 撤不回的操作没写 `fire` | 写 `fire ... compensate ...` |
| X0460 | 等待以后用了旧的值（警告） | 等待以后重新读 |
| X0480 | 没有网络权限 | 在 `x.pack` 里写 `allow net` |
| X0710 | 存进状态没写 `copy` | 写 `copy(...)` |
| X0713 | `resource` 的来源或解包方式不对 | 从 `files.open(path)?`、`live.open(req)?`、`fire live.open_send(req)?` 或 `fire feed.connect(req)?` 直接取得 |
| X0714 | 连接交给了别的依赖或被当作普通值 | 把编号直接交给原依赖，只保存取出的普通数据 |
| X0715 | 资源可能已关闭 | 把读取放在关闭前，检查分支和下一轮循环 |
| X0716 | 资源接口的成员不合要求 | 对照[自定义资源](../../spec/examples/resource_provider.x)检查 open、close 和首个参数 id |
| X0901 | 缺说明 | 在上一行写 `/// ...` |

全部编号见 [诊断说明](../../spec/diagnostics.md)。

### 离线核对系统包

已有格式 2 声明时，可以用 `x abi 声明.json --target 目标 --bind 请求.json 库.json` 检查目标、版本、摘要声明、隔离模式和逐项权限。[完整示例](../../spec/c-abi.md#5系统包绑定计划)输出的计划仍需宿主验证实际来源并独立放行。

### 分段复制、终端与时间

`std.io.Buffer.read_vectored(lengths)` 每段返回至多指定字节数，`write_vectored(parts)` 返回实际写入的总量。`copy_from(source: c, limit: 4096)` 返回已推进的新游标。只把返回值用于下次复制，避免重复字节。精确读用 `read_exact`，需要全写用 `write_all`。

`std.system.Console@1` 的 `info` 区分 `Standard` 三路的 `Endpoint`，`TerminalSize` 用字符格数。输入的 `InputMode.hidden` 只对终端生效，不能回退到普通回显。`read`、`write`、`flush` 需要 fire。`Clock@1` 的 `tick` 与 `sleep_until` 配合 `std.time.deadline` 和 `Deadline.remaining`，不把墙钟时间用于超时。两种接口都需要宿主提供。

`Clock.zone` 返回带版本的 `std.date.ZoneTable`。每条 `Transition` 给出变更时刻与新偏移。用 `offset_at` 查询偏移，用 `resolve` 将本地日历值转成 `Resolution`。明确处理 skipped、unique、repeated 和 `ZoneErr`，不可把范围不足当作跳时。

### 原始文件名与按对象保存

`std.os.Relative` 保存各层 `OsString`。它和 `OpenOptions` 的 `valid(windows)` 只做预检。`Files@1` 的 `open` 需要 fire，按 `FileTarget`、`Access`、`Creation` 和 sparse 打开 `FileId`。用 `resource` 限制借用。`FileLock` 控制整文件锁，`Sync` 区分数据和元数据。临时文件完整写入后才用 `Replacement` 发布。`Publication` 和 `PublishFailure` 分别记录可见性与同步证据，报错时不能直接假设文件未变。

`Directory@1` 单独放行，枚举返回 `DirectoryEntry`、`Metadata`、`NodeKind` 和可选 `FileIdentity`。`Permissions` 区分 Unix 模式与 Windows DACL。回收与永久删除各自授权。旧 Folder 不跟随链接。本组接口依赖宿主支持。

### 观察目录与比较快照

`std.os.Changes@1` 用 `WatchId` 取得一次观察期内的 `Listing` 和 `Hint`。把序号和单调时间交给 `Pending.decide`，依照 `Decision` 等待、重扫、报告冲突或停止。列表不完整时不能推断删除。`Listing.compare` 以原始名字生成 `Delta`，同名异对象单列冲突。`ScanError` 区分根变化、缺项、旧序号和无效数据。离线运行 `x run spec/examples/changes.x compare --json` 时传一个含 baseline 和 current 的 JSON 对象。

### 进程会话

`std.os.Sessions@1` 通过 `open(Spawn)` 启动已授权的固定程序。`SessionId` 只在所有者调用内借用，`ChildInfo` 的 pid 只供观察。`Transport` 选管道或伪终端，`Containment` 指定管理范围。需要整树保证时用 strict_tree，不支持就拒绝启动。

写入检查实际量，`close_input` 只关闭输入。按 `Channel` 区分 stdout、stderr 和合并的 terminal，`PipeRead` 分开数据、超时和 EOF。`join` 返回 none 只代表这次没有取得终态。`Completion` 保留实际退出状态、`StopReason` 和截断证据。`send_signal` 使用 `Signal` 和 `Recipient`，不接收任意 PID。`stop` 请求停止，`close` 释放会话。使用前需要宿主绑定。

### 受管本地通信

`Links@1` 按 `Backend` 和 `Role` 取得 `LinkId`，`Peer` 只用于观察。`Received` 区分完整消息、超时和正常结束，`frame_length` 检查四字节小端头与 4 MiB 限额。`Views@1` 按 `Source`、`Region`、`Rights` 和 `Sharing` 打开 `ViewId`。`fits` 和 `subrange` 核对范围，`permits` 判断缩权方向。`Destination` 与 `Ticket` 都要由宿主核验，不能通过发送一个数字取得对象。COM 和 D-Bus 各有目标专用包，不直接传原生指针。

### 按调用方放行网络

`std.net.Resolver@1` 解析 `Endpoint`，`Family` 指定地址族。`Listener@1` 用 `ListenerId` 等待一次性 `AcceptTicket`，`Tcp@1` 用 `TcpOpen` 和 `Route` 主动连接或取走连接。`TcpId` 上的 `StreamRead` 区分非空数据、超时和结束，`Half` 指定半关闭方向。`Udp@1` 使用 `UdpId`、`Membership` 和 `Datagram`，完整性见 `Integrity`。`Server@1` 用 `ExchangeId` 处理一次入站 HTTP 流式响应或 WebSocket 升级。

这些依赖仍需 x.pack 的 `allow net`。发起线的地址范围不包含密钥，不能代替宿主对监听、代理、解析结果、组播和实际目标的逐项放行。新提供方接入前只做编译和离线替身验证。
