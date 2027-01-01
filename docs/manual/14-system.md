# 14　系统接口

标准库里有不少接口和操作系统打交道：窗口、终端、设备、凭据等等。**接口在标准库里，不等于 `x run` 能提供它。** 用之前先看下面的表。

## 谁提供

在终端里用 `x run` 和 `xhost` 时，自带这些，放行以后就能用：

| 接口 | 做什么 | 怎样放行 |
|---|---|---|
| `net.Http`、`net.Live`、`net.Socket` | 联网 | `x.pack` 写 `allow net`，启动写 `--allow-net` |
| `net.Handler` | 提供网页（由你的线 `give`） | `x.pack` 写 `listen` |
| `fs.Folder`、`system.Folder` | 读写一个文件夹 | `--allow-read`、`--allow-write` |
| `system.Readers` | 打开一个文件，分几次读 | `--allow-read` |
| `process.Program`、`system.Program` | 运行一个程序 | `--allow-program` |
| `project.Project` | 改源码、测试、编译 | `--allow-project` |
| `cli.Terminal`、`system.Console` | 命令行程序的输入输出 | 只给有 `start` 的包：根包直接有，依赖包写 `--allow-console` |
| `os.Environment` | 读环境变量、参数和当前目录 | `--allow-env 线.键=名字,名字`，只给列出来的变量 |
| `os.Files`、`os.Directory` | 分段读写文件、遍历文件夹 | `--allow-read`、`--allow-write` |
| `os.Changes` | 文件夹里有变动时通知你 | `--allow-read` |
| `os.Sessions` | 运行一个程序，边跑边读写它 | `--allow-program` |
| `system.Clock`、`system.Events` | 单调时钟，等几件事里的一件 | 直接有 |

下面这些 `x run` 和 `xhost` **没有自带**。直接运行会说 `missing dependency`，要由嵌入 X 运行时的程序来提供：

| 模块 | 接口 |
|---|---|
| `std.net` | `Resolver`、`Listener`、`Tcp`、`Udp`、`Server` |
| 界面 | `window.Desktop`、`gui.Native`、`web.Browser`、`graphics.Graphics`、`graphics.Compute` |
| 声音和媒体 | `voice.Audio`、`voice.Speech`、`voice.Input`、`media.Media`、`media.Output` |
| 其他 | `jobs.Supervisor`、`ipc.Links`、`ipc.Views`、`devices` 的几个、`vault` 的几个、`admin` 的几个、`slots.Launcher` |

有几处现在做不到，会得到 `permission_denied`：`os.Directory` 彻底删除文件、建链接、改权限（放进回收站可以），给 `os.Sessions` 的程序设环境变量，`os.Environment` 的 `directory` 和 `version`。`system.Clock` 没有时区表，`zone` 总是 `not_found`，换算时区用 [`std.date`](11-reference.md)。

想要窗口、图标、双击就开的软件，用 X IDE 做，不用自己接这些接口。

两件事现在就能做：

- **这些模块里的普通函数随处能用**，不用谁提供，例如算排期、拆路径、检查清单。
- **接口可以自己提供。** 写一根 `give` 它的线就行，测试里的假线也是这样。

## 不用提供就能用的例子

每分钟做一次的事，电脑睡了几分钟，醒来以后补哪一次？

```x
use std.jobs
use std.os

/// 醒来以后该做第几次。每分钟一次，错过了只补最近的一次。
/// done: 做完的最后一次，从来没做过是 -1
fn next_run(now_ms: I64, done: I64) -> Option[jobs.Batch] {
    const every_minute = jobs.Schedule {
        origin_ms: 0,
        interval_ms: 60_000,
        policy: jobs.Missed.latest,
    }
    return every_minute.due(now_ms: now_ms, through: done)
}

/// Windows 路径里的文件名，不带扩展名。
fn title(path: String) -> String {
    const raw = os.wide(path)
    return raw.file_stem().unwrap_or(raw).display()
}
```

`Batch.slots` 是要做的次数的编号，全做完以后才把 `Batch.through` 存下来。`Missed` 有三种：`latest` 只补最近的一次，`skip` 错过的都不补，`bounded(n)` 从最早的开始，一次最多补 n 个。

## 出错的样子：`SystemErr`

`system` 里的接口出错时，得到一个 `system.SystemErr`，比一句文字说得清楚：

| 字段 | 说什么 |
|---|---|
| `kind` | 哪一类错误：`not_found`、`permission_denied`、`busy`、`timed_out` 等 |
| `origin` | 谁报的：`os` 是操作系统，`policy` 是你没有放行 |
| `raw` | 系统的错误码。`absent` 是确实没有，`not_recorded` 是当时没有记下来，都不是 0 |
| `progress` | 请求了多少字节，完成了多少 |
| `outcome_known` | 知不知道事情做成了没有 |
| `retry` | 能不能再试：`no`、`when_ready`（等情况变了）、`unknown` |

不知道做成没有的时候，不要自动再写一遍。

已有的错误可以换成它，用 `from_cursor`、`from_buffer`、`from_fs`、`from_process`：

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

传入两个字节时，`kind` 是 `unexpected_eof`，`progress` 记着要 4 个、完成 0 个。操作名写固定的短名字，不要放路径和内容。可运行的例子见[解析报文头](../../spec/examples/system_errors.x)。

另外三个方法帮你判断，都不会替你重试：`remaining_bytes` 算还差多少字节，`wait_for_ready` 说该不该等，`confirmed_not_started` 说程序是不是确定没有启动。

## 写一个命令行程序

普通的命令行程序是一根线，`x.pack` 里用 `start` 写明从它的哪个工具开始：

```pack count/x.pack
pack count @0.1.0
/// 数标准输入有几行字。
start Main.main
```

```x count/count.x
use std.cli

/// 数标准输入有几行字。
strand Main @1 {
    need term: cli.Terminal@1

    /// 程序从这里开始。
    /// argv: 命令行参数
    tool main(argv: List[String]) -> I64 {
        var lines = 0
        while true {
            const line = term.read_line() else {
                break
            }
            if not line.is_empty() {
                set lines = lines + 1
            }
        }
        term.print("\{lines}\n")
        return 0
    }
}
```

`x run count` 就运行它，`x run count -- 参数...` 把 `--` 后面的原样交给它，宿主的选项写在 `--` 前面。标准输入输出都归程序，所以能接在管道里。

开头的工具只有一个 `List[String]` 参数。不写返回类型，退出码是 0；返回 `I64`，就是退出码；返回 `Result`，`err` 时把错误写到标准错误，退出码是 1。按 Ctrl-C 时先拆出全部的线再退出。包里有 `start` 时，仍然可以用 `x run count 工具 名字=值` 单独调用一个工具。

读写终端用 `cli.Terminal`，根包里的线直接就有，依赖包里的要写 `--allow-console 线全名.键`。没有 `start` 的包拿不到终端，因为 `x run` 要用它来读命令。输出接到管道或文件时会攒着写，等新的输入以前、程序结束时才送出去。测试时用 `testing.FakeTerminal` 代替它。完整的例子见 [examples/pick](../../examples/pick/README.md)，从标准输入里挑出有某段文字的行。

## 命令行参数和终端上的文字

`std.args` 读命令行参数，帮助由它自动写。`std.cli` 给文字加颜色、画进度条、排表格。它们只处理文字，随处能用：

```x
use std.args
use std.cli

/// argv: 命令行参数。得到要显示的一行。
fn greet(argv: List[String], is_terminal: Bool) -> Result[String, args.Stop] {
    const c = args.command(name: "greet", about: "Says hello.", args: [
        args.flag(name: "loud", about: "In bold.").short('l'),
        args.number(name: "times", about: "How many times.").default("1"),
        args.input(name: "name", about: "Who to greet.").required(),
    ])
    const got = c.parse(argv)?
    const name = got.get("name").unwrap_or("")
    var out = "Hello, \{name}!"
    if got.has("loud") {
        set out = cli.paint(s: out, style: cli.Style.bold, on: is_terminal)
    }
    const times = got.number("times").unwrap_or(1)
    return ok("\{out} x\{times}\n")
}
```

- `greet --times 3 -l Ann`、`greet Ann --times=3` 都行。写错了、写了 `--help`，得到 `err(args.Stop)`：显示它的 `message`，用它的 `code` 退出。
- `args.value` 是后面跟文字的选项，`many()` 让它可以写好几次，`with([...])` 加子命令。全部在[规范第 37 节](../../spec/std.md#37stdargs)。
- `cli.bar(done: 52, total: 100, width: 10)` 是 `[=====>    ]  52%`；`cli.table(rows)` 把几列对齐，汉字按两格算。

## 终端和时间

`system.Console` 读写标准输入输出。`info` 说一路是终端、文件还是管道；读密码用 `InputMode.hidden`，它只在终端上有效；`read`、`write`、`flush` 要写 `fire`。

算超时不要用墙上的钟，用户会改它。用 `std.time` 的 `deadline` 和 `remaining`，时刻由 `time.monotonic()` 或 `system.Clock` 的 `tick` 给出。

时区规则用 `Clock.zone` 取得，得到 `date.ZoneTable`。`offset_at` 查某一刻差几小时，`resolve` 把当地时间换成时刻。夏令时切换时，有的当地时间不存在（`skipped`），有的出现两次（`repeated`），两种都要处理。

## 文件的更多操作

`std.fs` 够用时就用 `std.fs`。下面几种情况才用 `std.os`：

- **文件名不是正常的文字。** `OsString` 原样保留系统给的名字，`strict` 换成文字，换不了是 `none`；`display` 只用来给人看。拆开用 `path`、`parent`、`file_name`、`file_stem`、`extension`，拼起来用 `join`、`join_paths`，比较位置用 `relative_to`、`strip_prefix`。这些只算文字，不代表有权限访问。
- **要锁文件，或者保证写完整。** `os.Files` 打开得到 `FileId`，有整文件锁 `try_lock`、写到磁盘 `sync`。先写临时文件，完整了再 `publish`，别人不会看到写了一半的内容。
- **要链接、权限、回收站。** 用 `os.Directory`。
- **要知道文件夹里什么变了。** `os.Changes` 先给一份 `Listing`，再一条条给提示 `Hint`。把提示交给 `Pending` 的 `decide`，它告诉你等一等、重新扫描，还是有冲突。两份列表用 `compare` 比较。列表不完整时，不能说少了的文件就是删了。

## 一直开着的程序

`process.Program` 运行一次就结束。要和一个程序来回对话，用 `os.Sessions`：`open` 启动，`write` 写给它，`read` 读它说的，`close_input` 告诉它说完了，`join` 等它结束，`stop` 让它停，最后 `close`。

`join` 返回 `none` 只是这一次没有等到，不是结束了。程序的进程号只用来看，不能拿来控制别的程序。

## 本机的程序之间

`ipc.Links` 传一条条消息，每条最多 4 MiB。`ipc.Views` 共用一块内存，打开时写明能读还是能写，只能收紧，不能放宽。对方是谁，由宿主核对，不能靠对方自己报一个编号。

用共享内存控制 Go、C、Python 写的程序，更简单的办法是膜，见[第 10 章](10-upgrade.md)。

## 更底层的网络

一般用 `net.Http`、`Live`、`Socket` 就够了。`std.net` 里还有 `Resolver`（查地址）、`Listener` 和 `Tcp`、`Udp`、`Server`（分段回答请求）。它们同样要在 `x.pack` 里写 `allow net`，还要由宿主逐项放行。

## 其余的模块

每个模块都有一个可以检查的例子，照着看最快：

| 模块 | 做什么 | 例子 |
|---|---|---|
| `std.window`、`std.gui` | 窗口、按钮、文字编辑 | [双窗口便签](../../spec/examples/notebook.x) |
| `std.web` | 用网页做界面，核对消息是谁发的 | [网页便签](../../spec/examples/pages/pages.x) |
| `std.graphics` | 画图形，用显卡计算 | [经纬场景](../../spec/examples/orbit.x) |
| `std.voice` | 录音、听写、快捷键 | [听写](../../spec/examples/dictation.x) |
| `std.media` | 图片、PDF、打印、截屏 | [读 PDF](../../spec/examples/read_pdf.x) |
| `std.devices` | 设备、串口、摄像头、打印机 | [外设](../../spec/examples/peripherals.x) |
| `std.vault` | 系统里的身份和凭据 | [连接配置](../../spec/examples/profile.x) |
| `std.jobs` | 任务只开一个，断了接着看，错过了补上 | [恢复计划](../../spec/examples/planner.x) |
| `std.slots`、`std.release` | 升级安装好的软件，核对发布清单 | [安装](../../spec/examples/installer.x) |
| `std.admin` | 看系统资源，做有回执的维护 | [资源查看器](../../spec/examples/service_monitor.x) |

每个接口的准确规定见[规范的标准库一章](../../spec/std.md)。

## 调用 C 写的库

`x abi` 根据一份 JSON 声明算出 C 结构体的布局，生成对应的 X 记录、C 的检查代码或头文件：

```powershell
x abi record.json --target x86_64-pc-windows-msvc --emit x
```

加 `--bind 请求.json 库.json` 时，离线核对库的摘要、目标和权限，得到一份计划。它不会装载库，也不代表已经放行。写法见 [`spec/c-abi.md`](../../spec/c-abi.md)。
