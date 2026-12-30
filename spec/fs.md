# X 语言规范 · 文件和程序

版本：v0.1 草案（2026-12-23，排期 T5）。宿主部分见需求单 066 和 [`runtime/README.md`](../runtime/README.md)，都做好了。

线要读写用户的文件、运行用户装好的程序，都通过依赖。2026-12-25 增加 `std.system.Folder@1`（第 2.1 节）和 `std.system.Program@1`（第 5.1 节），与 `std.fs.Folder@1` 和 `std.process.Program@1` 并存。

## 1　要点

- **一个依赖就是用户放行的一个文件夹**：线写 `need photos: fs.Folder@1`，用户放行 `D:\照片`，`photos` 就是 `D:\照片`。线碰不到别的地方，路径都相对于它。要几个文件夹就写几个依赖。
- **一个依赖就是用户放行的一个程序**：`need git: process.Program@1`。没有"运行任意命令"的办法。
- **默认什么都没有。** 没放行时和没有提供方一样：必需的依赖让线等着，`optional` 的不进入 `during`。
- **可以在运行中放行和收回。** 用户在界面里选了一个文件夹，依赖就来了。收回时拒绝新的普通操作，已经开始的写入可以写完。线用 `during` 写“有了以后做什么”。收回和后台工作结束的区别见第 4 节。

```x
use std.fs

/// 相册。
strand Album @1 {
    need photos: fs.Folder@1

    /// 有多少张照片，包括里面的文件夹。
    tool count() -> Result[I64, fs.FsErr] {
        var folders = [""]
        var found = 0
        var next = 0
        while next < folders.len() {
            const here = folders.get(next).unwrap_or("")
            set next = next + 1
            for e in photos.list(here)? {
                if e.is_folder {
                    folders.push(e.path)
                }
                if e.extension() == "jpg" {
                    set found = found + 1
                }
            }
        }
        return ok(found)
    }

    /// 写一份说明，放在相册里。
    /// about: 说明
    tool describe(about: String len 1..=2000) -> Result[Unit, fs.FsErr] uses fire {
        fire photos.write(path: "说明.txt", data: about.bytes())?
            compensate none
        return ok(())
    }
}
```

## 2　`fs.Folder@1`

| 成员 | 说明 |
|---|---|
| `place()` | 它在电脑上的完整路径，用这个系统的写法。只用来给人看，或者传给别的程序 |
| `can_write()` | 用户放行了写没有。没放行写时，改动的成员都返回 `denied` |
| `list(path)` | 直接在里面的，不包括更里面的，按路径排序 |
| `about(path)` | 一个文件或者文件夹的情况 |
| `read_text(path)` | UTF-8 文本的全文。开头的 BOM 去掉，换行保持原样。不是 UTF-8 是 `not_text` |
| `read(path, start, len)` | 一段内容。`start`、`len` 是负数时断线（`fail`） |
| `write(path, data)` | 整个文件换成这些内容。先写在旁边再改名，不会留下半份；需要的文件夹自动建好 |
| `append(path, data)` | 接在末尾 |
| `make_folder(path)` | 新建文件夹 |
| `rename(path, to)` | 移动、改名，不会盖掉已有的 |
| `remove(path)` | 放进回收站。这个系统或者这个磁盘没有回收站时返回 `failed`，不会直接删掉 |

- 改动的成员都 `uses fire`：写了就是写了，撤不回来。
- `read_text`、`write`、`append` 一次最多 16 MiB，`read` 一次最多 4 MiB，超过是 `too_large`。`list` 最多 1 万项，超过是 `too_large`。
- 每个成员都是等待点，等的时候这根线照常让出执行权。调用被取消时，读的马上放弃，写已经开始就写完。
- `fs.join(folder, name)`、`e.name()`、`e.extension()` 是处理路径的小函数。

### 2.1　`system.Folder@1` 的结构化错误

`use std.system` 后可声明 `need files: system.Folder@1`。它与 `fs.Folder@1` 有不同的完整接口名。两个接口的成员次序、参数、成功值、效应和等待行为相同。`place` 和 `can_write` 仍直接返回值。其余九个成员的错误类型为 [`system.SystemErr`](std.md)，`list` 和 `about` 的条目仍为 `fs.Entry`。见[完整声明](../std/x/system.x)和[读取示例](examples/folder_errors.x)。

实际提供方按依赖的接口返回结果。放行仍用同一种文件夹授权，适用第 3、4 节和原有读写限制。两个键可分别使用两种接口。同一键换线后，按新调用的声明选择结果布局。在途调用保留原布局。`give` 仍要求接口全名和主版本相同。旧宿主不提供新接口时须升级宿主或继续使用旧接口。不得把 `FsErr` 的内存解释为 `SystemErr`。

内置宿主对一次操作只执行一次请求。操作名是 `fs.` 加成员名。只在该请求返回错误时交付其结构化原因，不另查文件或解析系统文字。取消、断线和负 `start`、`len` 仍按原规则处理。返回的错误不包含路径、文件内容、偏移量、系统消息或调用参数。成功值里的文件名和内容照常返回。

| 字段 | 内置提供方的约定 |
| --- | --- |
| `origin`、`kind` | 只读授权、受保护位置和隐藏项统一给 `policy`、`permission_denied`。系统拒绝给 `os`、`permission_denied`。非法路径给 `library`、`bad_path`。缺失、已存在、种类不符、占用、非文本和超限分别对应 `not_found`、`already_exists`、`wrong_kind`、`busy`、`invalid_utf8`、`too_large`。授权根改变可用 `other("root_changed")`，未细分的 I/O 用 `other("io")`。以发生处的原因分类，可能比旧分支更精确 |
| `raw` | 保留宿主取得的 `errno`、`win32`、`ntstatus` 或 `hresult` 域。原始 32 位值无符号扩展为 `I64`。策略和本地校验没有系统码时给 `absent`，缺少记录时给 `not_recorded` |
| `progress` | 读写用 `bytes`，以本次请求量、实际完成量为准。`read_text` 未指定长度，按去 BOM 和解码前读入的字节计。未知或超出 `I64` 的单项为 `none`。非字节单位在本版给 `not_applicable`。成功短读与 EOF 沿用第 2 节的返回值 |
| `outcome_known`、`retry` | 按是否确定操作的实际效果及能否重试分别传递。事前拒绝时字节完成量为零。可能发生部分写入而无法确认时，不能填零，不能自动重放 |

`system.from_fs` 只能转换旧接口已经给出的错误。它不重新调用文件操作，也无法取得旧结果未记录的原始码。

### 2.2　持有同一文件的只读资源

[`std.system.Readers@1` 声明](../std/x/system.x)与[取样示例](examples/file_reader.x)。支持它的宿主复用文件夹放行、相对路径和保护规则。它占独立依赖键，不给 `Folder@1` 增加成员。旧宿主缺少接口时不可退回到每次按路径重开文件。

| 成员 | 成功时的约定 |
| --- | --- |
| `open(path: String)` | 取得一次打开的普通文件 `ReaderId`，逻辑位置为 0。再开同一文件的位置独立。改名或路径被替换后，仍读原对象 |
| `read(id, len: I64)` | 从当前逻辑位置读，交付 `ReadChunk` 时按其中 `data: Bytes` 的实际字节数推进 |
| `read_at(id, start: I64, len: I64)` | 从绝对字节位置读，返回相同的块，不改变逻辑位置 |
| `position(id)`、`set_position(id, start: I64)` | 查询 `I64` 位置或设置绝对位置并返回 `Unit`。可以超过文件末尾，不改变文件大小 |
| `close(id)` | 直接返回 `Unit`，停止接纳。重复关闭旧编号无作用，不得关闭新对象 |

除 `close` 外均返回 `Result[成功类型, SystemErr]`。`id` 为 `ReaderId`，底层 `distinct I64`，不能凭数值取得权限。取得、使用和关闭只影响调用内的资源，无 `fire`。内置提供方必须检查实例、线、调用作用域、依赖键、放行代、种类和资源代。关闭、失效或不属于该调用的编号统一报 `closed`，不能探测别人的资源。打开失败、取消、发布失败归还预留。打开被拒适用第 2.1 节。

**长度与结束。** `start` 和 `len` 负数沿用 `Folder.read` 的断线规则。一次最多 4 MiB，超出给 `too_large`。起点加请求量须能用非负 I64 表示，越界给 `invalid_position`。`ReadChunk.eof: Bool` 只表示本次正容量读取已经观察到文件末尾。读满或请求零字节时为假。短读可以同时给出字节与真。EOF 不释放资源，追加后可以再读。文件缩短不回拨位置。操作名为 `fs.open_reader` 或 `fs.reader.` 加方法名，部分读取后失败不交付数据，`progress` 保留已知完成量。

**提交时机。** 单个资源一次只借给一个操作，冲突报 `busy`，关闭与撤权仍能发起。顺序读与定位先保留旧位置。只有成功结果被等待方接收时才提交新位置，与取消只允许一方胜出。提交前取消、失败、关闭或撤权不推进，不得迟到覆盖后来的位置。已交付的读取即使调用方随后取消也不回滚。取消沿原通道通知一次。未交付表示调用方没有消费这次数据，底层读取仍可能已执行，文件内容也可能变化。

**回收。** 显式关闭、调用结束、换线和撤权都能使旧资源失效。关闭不必同步等阻塞线程退出。后台工作在真正退出前持有原对象与原代登记。空闲时释放并发许可，保留资源配额和授权登记。文件释放及在途工作结束后才能确认该代排空。新放行不得恢复旧引用。见[资源引用](types.md)和[第 4.1 节](#41收回与排空)。

## 3　路径

- 相对于放行的文件夹，用 `/` 分隔。空字符串是文件夹自己，只能用在 `list`、`about`、`make_folder` 里。
- 绝对路径、`..`、`.`、空的段、反斜杠、冒号、控制字符，以点或空格结尾的段，`con`、`nul`、`com1` 之类的设备名，都是 `bad_path`。
- 路径中间有符号链接、目录联接的，一律是 `denied`，不管指到哪里；`list` 也不列出。放行的文件夹自己可以是链接，放行时就换成真正的位置。
- 放行的文件夹里面，有些东西照样不给：名字以 `.` 开头的文件和文件夹，宿主自己存数据的目录（`--state`）。`list` 不列出，读写是 `denied`。
- `Folder@1` 只接受能用 X 字符串无损表示的路径。放行时若解析后的根路径不能表示，打开失败。枚举时，Linux 上含无效 UTF-8 字节的名字和 Windows 上含未配对 UTF-16 代理单元的名字会被跳过。不能用替换字符拼出另一条路径代替原名。

## 4　宿主怎样放行

启动时：

| 参数 | 含义 |
|---|---|
| `--allow-read 线全名.键=文件夹` | 只能读 |
| `--allow-write 线全名.键=文件夹` | 能读能写 |
| `--allow-program 线全名.键=程序的完整路径` | 能运行这个程序 |

运行中用控制通道（`--control`）：

| 命令 | 结果 |
|---|---|
| `{"op":"allow","strand":线全名,"key":键,"folder":文件夹,"write":true}` | `null`。同一个键已经放行过时先收回原来的 |
| `{"op":"allow","strand":线全名,"key":键,"program":程序}` | 同上 |
| `{"op":"disallow","strand":线全名,"key":键}` | 选中的放行已排空时返回 `null`。从未放行过也返回 `null` |

- `allow` 在开始替换前检查依赖和目标。键不存在（下述 `early` 除外）、类型不对、文件夹或者程序不存在时，返回说明原因的错误，保留原放行。替换过程中，若收回原放行超时，本次不安装新放行，也不恢复原放行。
- `allow` 可以加 `"early":true`：现在这根线没有这个键也先记下，换成有这个键的版本时生效。新版本多了一个必需的 `Folder`、`Program` 依赖时要这样做，否则换线因为缺少依赖而失败。文件夹或者程序不存在照样报错；键已经有时 `early` 不起作用。换线失败时记下的还在；新版本里这个键的类型对不上，按没有放行处理，多一个 `fault` 事件。`disallow` 或者拆出这根线时删掉。
- 换成新版本时，放行过的仍然有效。新版本多要了这两种依赖，不算权限变多：没有放行，它就没有。`optional` 的缺着照常运行；必需的缺着时换不上，先用 `early` 放行。
- 宿主不替用户记住，下次启动要重新写明。记住是启动它的程序的事。
- 别的线 `give` 了 `Folder@1`、`Program@1` 时，用那根线（测试里的假线就这样写），规则同 `net.Http`。

`x build --json` 的每个线镜像一行里，`needs` 列出这根线需要的放行，例如 `[{"key":"photos","kind":"folder","optional":false}]`。两种文件夹接口的 `kind` 都是 `folder`，程序仍是 `program`。`x run` 对两种文件夹给出相同的放行提示。

### 4.1　收回与排空

每次放行单独记账。`disallow` 选中这个运行时实例、这根线、这个键当前的放行。没有当前放行时，检查同键仍在排空的所有旧放行。重新放行以后再按键收回，选中的是新放行。

1. 收回开始，拒绝新的普通操作。已排队的操作取得名额后也要重新检查。宽限期内仍可为撤销效应发起操作。
2. 宽限结束或提前完成撤销后，连撤销效应也不能再发起操作。此时后台可能仍在工作。读调用可以先取消，已经开始的写入允许收尾。程序用放行的文件夹作工作目录时，在程序和文件夹两处都登记到受管进程清理结束。
3. 停止接纳一切操作，且选中的放行所登记的后台工作全部退出，才算排空。排空无需等待 X 收到结果或整根线拆出，也不保证管理范围外的子进程已经退出。

`disallow` 共用一个宽限和等待预算。超时返回错误，不恢复权限。没有重新放行时可以再次按键确认。宿主并发收回同一次放行时沿用首次收回的宽限期。并发替换遇到正在收回的放行，或发现另一调用已经替换了原放行，会报错。

嵌入式 Rust 宿主若要跨同名重新放行复核，保留 `Runtime::revoke_local(strand, key, grace)` 返回的 `LocalDrain`。`is_closed()` 检查是否停止接纳一切操作，`wait(Duration::ZERO)` 检查是否排空。两者都只查当时选中的放行。非零宽限不能抢占已进入的同步编排步骤。需要单独限制等待时间时，首次收回传零宽限，保持调度器运行，在管理线程上调用凭据的 `wait(timeout)`。这些接口不增加 X 方法或控制命令。

## 5　`process.Program@1`

| 成员 | 说明 |
|---|---|
| `place()` | 程序的完整路径 |
| `run(call)` | 运行一次，等它结束，返回 `Output`：`code`、`out`、`err`、`is_cut` |

- `process.Call.of(args)` 是最简单的：没有输入，最多一分钟。要改别的，写成 `Call { args: ..., folder: some(photos.place()), input: ..., limit: 5min }`。
- **参数一项一个，原样交给程序**，不经过命令行解释，里面有空格、引号也不用处理。所以 Windows 上不能放行 `.bat`、`.cmd`：系统会把参数当成命令再解释一遍。
- `folder` 要是放行给**这根线**的文件夹或者它里面的，否则是 `denied`。没写时在一个空的临时文件夹里运行。
- 程序自己说失败（退出码不是 0）是结果，不是错误。`ProcessErr` 只表示没有运行成。
- 标准输出、标准错误各最多留 16 MiB，超过的丢掉，`is_cut` 是 `true`。文字用 `text.decode_lossy(out.out)`。
- 超过 `limit`、调用被取消、线停用时，这个程序和它启动的程序都结束。例外：Linux 上自己另开会话（`setsid`，常见于后台服务）的程序不会一起结束。`limit` 最多一小时。
- 宿主按名称过滤继承的环境变量。把名称转成大写后，含 `KEY`、`TOKEN`、`SECRET`、`PASSWORD` 或 `PASSWD` 的项不会传给程序。其它变量仍可能包含敏感信息。启动时不弹黑窗口。
- **运行的程序有用户自己的权限**，它能做什么由它自己决定，宿主管不到。所以放行一个程序，比放行一个文件夹要慎重。

### 5.1　`system.Program@1` 的调用结果

需要区分进程终态与调用失败时，可声明 `need app: system.Program@1`。它与 `process.Program@1` 的成员顺序、`place()`、`run(call: process.Call)` 的参数、`fire` 效应、工作目录、时限、取消和放行规则相同。两者的构建清单都标为 `program`，对应同一类 `--allow-program` 放行。只有支持所声明接口的提供方才能响应，`give` 必须匹配完整接口名和版本。旧宿主需要升级或继续使用旧接口。不得按另一接口的布局解释结果。同键换线时，按每次调用开始时的合同选择布局。

`run` 只运行一次，返回 `Result[system.ProcessOutput, system.ProcessFailure]`。旧接口的返回类型和退出码映射不变。见[完整声明](../std/x/system.x)和[版本查询示例](examples/process_status.x)。

**已取得运行结果。** `ProcessOutput.status` 为 `ExitStatus`。正常退出给 `exited(code: I64)`，Windows 的 32 位退出码无符号扩展。由信号结束给 `signaled(number: I32)`。没有可靠证据时给 `unknown`。非零退出和观察到的信号终止均可作为成功交付的结果。不得从旧返回码反推信号，也不能凭信号推算是谁发起了停止。`is_ok()` 仅在 `exited(0)` 时为真。

`out` 和 `err` 各保留至多 16 MiB 的字节。`out_cut`、`err_cut` 分别记录已知因容量限制丢弃的字节是否存在，`is_cut()` 为二者的逻辑或。未观察到截断不能证明子孙进程已经关闭所有管道。保留长度不代表写入总量。

**调用失败。** `ProcessFailure` 包含以下三项。失败不额外交付程序输出。

| 字段 | 约定 |
| --- | --- |
| `cause: SystemErr` | `operation` 为 `process.run`，`progress` 为 `not_applicable`。保留实际来源与可用系统码，结构化错误中不含路径、参数、环境、输入输出或系统消息。不得重试执行 |
| `phase: ProcessPhase` | `request` 为参数、排队准备或启动前时限。`directory` 为工作目录授权或临时目录准备。`launch` 为启动。`running` 为运行、等待或停止。`response` 为交付结果。证据不足给 `unknown` |
| `state: ProcessState` | `not_started` 确认没有启动。`started(status)` 确认已经启动，其中 `status` 为观察到的 `ExitStatus`，缺少终态时为 `unknown`。连是否启动都不能确认时用外层 `unknown` |

例如目录验证通过后，零时限给 `timed_out`、`request`、`not_started`。启动后超时给 `timed_out`、`running`、`started(status)`，终态按实际观察填写。两者都不能凭超时补造系统码。程序一旦启动，单凭回收或退出不能断定外部效果。取消与断线继续走原通道，不因此生成第二个返回结果。换线取消在途调用时只交付一次取消，后续调用使用新接口。工作目录可来自同线获准的两种文件夹接口，拒绝时不得泄露未放行的目录是否存在。

### 5.2　组合读取器、程序和文件夹

[二进制过滤示例](examples/filter.x)分别申请 source、transform 和 sink。仅将可信程序和允许该程序处理的输入放在一起。程序仍具有自身的系统权限。每次读最多 1024 字节，累计最多 8192 字节。恰好填满时仍要确认 EOF，短读本身不代表结束。空块没有 EOF 时停止，避免反复空转。关闭读取器后再启动一次程序。

调用失败保留阶段和进程状态。成功交付的非零退出或任一路截断另报 rejected。只有确认零退出且输出完整时才追加一次。追加失败时程序已经运行，文件可能已经改变，保留实际进度与来源，不自动重放。这里的两个 `compensate none` 均不提供回滚。

## 6　测试

测试宿主不提供真实文件夹和程序。`std.testing` 的 `FakeFolder` 和 `FakeProgram` 分别提供 `fs.Folder@1` 和 `process.Program@1`。使用 `system.Folder@1` 时可把 `FakeFolder` 织入为 `storage`，再织入 `FakeSystemFolder` 提供新接口。用它的 `fail_next` 指定一次结构化错误，详见 [testing.md 第 4.1 节](testing.md)。

`testing.FakeSystemProgram` 提供 `system.Program@1`，可准备任意退出状态、输出和失败，详见 [testing.md 第 4.1 节](testing.md)。

## 7　以后再做

用 `x run`、`xhost` 的命令行放行下面这几样。现在只有嵌入 X 的宿主能放行：

- 观察目录的变化：[changes.md](../runtime/core/changes.md)，一次看一层；
- 和正在运行的程序对话：第 9 节，做法见 [sessions.md](../runtime/core/sessions.md)；
- 只放行单个文件：[consent.md](../runtime/core/consent.md)。

## 8　按对象打开与目录操作

`std.os.Files@1` 与 `std.os.Directory@1` 分别表示按对象操作的文件授权和按目录项操作的授权。两者都需要单独绑定。第 2 节的 Folder 和 Readers 不变，不因这里能操作链接就跟随链接。现有命令行开关不会自动提供这些新接口。

### 8.1　名字、对象与权限

`Relative.names` 按层存放本机原始 OsString。空列表表示授权根。`valid(windows)` 只做词法预检，拒绝混用平台、空段、零单元、点、双点和斜杠。Windows 另拒绝冒号、反斜杠及尾点尾空格。Linux 保留反斜杠和非文本字节。展示文本不能用于重建路径。宿主仍须拒绝保留名、设备和特殊命名空间，按已绑定根逐段核验，不得先拼接全文再按路径打开。单个文件放行只能用 single，不能据此访问父目录。

每个句柄校验实例、键、授权代和所有者调用。与 Readers 一样，结束、撤销和换线时回收，不能把关闭当成排空证明。目录枚举返回原始名称和当时的 Metadata，内容可能已经过时。需要当前状态时重新查询。不可用字段为 none。FileIdentity 的卷与对象标识只用于比较，不充当授权凭证，关闭后同一编号可能复用。原对象改名后已打开句柄仍指向原对象。

### 8.2　Files

`open(options)` 用 fire，返回 `FileId`，可写成 `resource f = fire files.open(options)?` 后接补偿。所有修改、锁、同步和发布都要 fire。`close` 幂等，释放锁，未发布的临时对象由提供方清理。关闭不代替同步，不自动重试。

- `OpenOptions.valid(windows)` 先检查组合。single 只能 existing。child 必须指定非空相对路径。temporary 只能在授权目录内以 update 与 exclusive 创建，不覆盖已有名字。read 只打开已有对象。update 可读写。append 只写，按一次系统追加操作处理。truncate 仅允许 update 且文件必须已存在。open_or_create 不截断已有文件。exclusive 不允许先查存在再覆盖。sparse 仅允许独占创建，不支持时不得悄悄忽略。
- 顺序读写按实际字节推进。`seek(io.SeekFrom)` 复用内存游标的有符号偏移规则。`read_at/write_at` 不改变顺序位置。append 禁止定位和按位置写。每次最多 4 MiB，位置、长度与可预见的末尾需在非负 I64 范围。`resize` 不移动位置。读取使用 system.ReadChunk。正长度写允许短写，不能把零进展当成功。失败保留已知字节进度，取消时无法确认的结果标为未知。
- `try_lock` 非阻塞请求整文件共享或独占锁，冲突返回 busy。不暗示能阻止不遵守建议锁的进程。`unlock` 释放本句柄的锁。`sync(data_only)` 要求数据及读取所需信息，full 还要求文件元数据。目录同步单独记录。

### 8.3　发布、备份与恢复

[保存示例](examples/save.x)先在根内建立临时对象，完整写入后才尝试一次 publish。只允许在临时对象所在目录内原子替换普通文件或发布新文件。拒绝跨卷、目录、重解析点及链接，不退化为复制再删除。目标与可选备份必须不同，备份需要已有目标并要求独占新名。备份成功后发布仍可能失败。不得覆盖已存在的备份。发布开始后本句柄只允许关闭，不重复发布。清理只针对原临时对象，不能依据旧名字误删后来出现的文件。

`durable` 为真时，先同步文件，准备备份，再原子发布，最后同步目录。成功要求可见并完成所请求的同步。不支持时尽量在首次修改前拒绝。`Publication.visible` 指本次变更是否已对目录可见，`backup_created` 指是否已创建备份，未知为 none。`file_synced` 和 `directory_synced` 只记录确认完成的步骤。目录同步失败可以同时有 visible 为真和调用失败，此时保留 PublishFailure 中的原始原因和证据，重新核对现状，不重放写入。同步成功不保证所有存储硬件断电后都可恢复。

### 8.4　Directory

`entries`、`metadata` 和 `link_target` 不跟随链接。读取链接原文不授予指向对象的权限。make 只建一层。copy_file、rename、hard_link、symbolic_link 不覆盖，源与目标均须在本授权范围内。符号链接由提供方按目标目录构造指回已核验源的相对内容。创建链接另行放行，不允许通过链接扩大权限。目录项变更不能针对根本身。

权限读取与设置按对象核实。unix_mode 只接受普通权限位，windows_dacl 使用已验证的自相对安全描述符中的 DACL，不能顺带修改所有者或审计项。平台不支持时明确失败，不互相推算。recycle 和 delete_permanently 需要不同授权，不允许从回收失败回退为永久删除。二者只处理指定的文件、链接本身或空目录，不递归。目录 sync 不替代文件同步。

错误沿用 system.SystemErr。操作名按 `files.` 或 `directory.` 加成员名，类别不够时用 other 的稳定名称，如 unsupported。不得泄漏路径、原始输入或系统诊断正文。身份与锁发生变化、无法安全核权或实施时均应停止，不能扩大权限。

## 9　受限进程会话

`std.os.Sessions@1` 是调用内的资源接口。用 `resource child = fire sessions.open(request)?` 和补偿发起一次 Spawn。程序来自放行键，不能传入可执行文件名、任意 PID 或系统句柄。旧 `Program@1.run` 和它的目录、结果、错误布局不变。此处是新接口，真实进程需要宿主支持。

### 9.1　启动与身份

- `Spawn.valid(windows)` 做词法预检。args 按本机原始单元传递，不经 shell，允许空参数。environment 只在子进程的受限环境内应用。none 表示移除，空值表示设置为空。拒绝混用平台、内嵌零、空变量名、等号和重复原始名。Windows 宿主还要拒绝系统比较下重名的变量。不得修改宿主自身环境或自动继承密钥和控制句柄。
- directory_key 是同一实例已放行的目录键，只使用其根，未提供时用新的空临时目录。程序与目录授权都登记到实际回收结束。启动前检查参数、平台、目录、权限、限额和隔离。limit 是正的单调时长，包含启动后的全部执行时间。capacity 是每路保留的未读字节上限，范围 1 到 4194304。平台参数总量及实例进程数另受宿主限制。
- child 只管理直接子进程。group 要求建立独立的受管组，不能保证拦住主动脱组的子孙。strict_tree 要求启动前已有强制整树约束能力，不能仅凭进程组或事后枚举承诺。达不到时启动前拒绝。`info` 返回真实模式和仅供展示的 pid。所有动作基于持有的进程对象或等效不可混淆身份，进程退出后不得凭旧 pid 重新定位。
- 打开失败保留 `system.ProcessFailure` 的阶段、启动状态和原始原因，操作名为 sessions.open。连启动与登记之间的故障也要回收已启动的对象。无法判定是否已启动时不允许自动重试。

### 9.2　输入输出

`Transport.pipes` 分开标准输出和标准错误。`pty(size)` 在 Windows 请求 ConPTY，在 Linux 请求 PTY。行列数各 1 到 32767。只读合并后的 terminal 通道，不虚构第二路。控制码和换行变换由终端模式决定。resize 只可用于终端。不可用时明确失败，不回退到普通管道。终端模式、前台组和继承句柄在所有退出路径清理。

write、close_input、resize、send_signal、stop 都使用 fire。write 交付已写字节数，短写只推进已确认前缀。close_input 幂等地关闭写端，不影响读端。PTY 无法独立半关闭时返回 unsupported，不能用合成 Ctrl-D 冒充 EOF。对端已退出或断管时保留实际错误与字节进度。读写单次最多 4 MiB，read 长度必须为正。write 空请求不发 EOF。

宿主在进程运行时并发排水，即使 X 先等待进程结束或只读一路也不能死锁。满时保留已接收前缀，丢弃后续超限数据并继续排水，该路截断标志一直为真。read 返回正长度 chunk、timeout 或 eof(truncated)，收到 EOF 前先交付已保留的字节。EOF 可重复读取。读取消与交付只能一方成功，未交付数据不可悄悄当成已读。

### 9.3　等待、信号与停止

read 和 join 的 timeout_ms 取 0 到 60000。零为立刻查询，等待过期分别返回 timeout 和 none，不停止进程。join 在进程已收割且输出排水结束后返回并缓存 Completion，仍允许取出保留的输出。管道故障或无法确认排水完成报告错误。状态值沿用 `system.ExitStatus`，终端合并截断记 out_cut，err_cut 为假。

stop 对本授权的受管范围请求停止，可重复。停止请求不证明已经退出。StopReason 记录首次触发宿主停止流程的原因，自然结束为 none。send_signal 对 child 或已核验的 group 发指定请求，不能选择任意进程组。未授予、平台不支持、已退出或身份不明时拒绝。信号请求成功不证明终止或对应退出状态。

close 放弃会话并触发未结束任务的清理。调用结束、撤权、换线及超时也必须停止、排水和收割，不能借释放编号绕过配额或将旧结果交给新代。取消和撤权不承诺可读终态，后台工作排空另查。系统错误的 operation 为 sessions. 加成员名。

[会话示例](examples/exchange.x)只尝试一次写入，关输入后等待，再分别取一个输出块。wait_expired 表示没有按时取得最终结果，随后关闭并交给提供方回收。只适合小块输入输出，不自动重发。
