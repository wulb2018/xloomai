# X 语言规范 · 文件和程序

版本：v0.1 草案（2026-12-23，排期 T5）。宿主部分见需求单 066 和 [`runtime/README.md`](../runtime/README.md)，都做好了。

线要读写用户的文件、运行用户装好的程序，都通过依赖。标准库模块是 `std.fs`、`std.process`，源码 `std/x/fs.x`、`std/x/process.x`。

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

`x build --json` 的每个线镜像一行里，`needs` 列出这根线要的这两种依赖：`[{"key":"photos","kind":"folder","optional":false}]`，`kind` 是 `folder` 或 `program`。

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

## 6　测试

测试宿主不提供这两种依赖。测试里织入一根 `give` 它的假线，用内存里的内容代替：`std.testing` 有现成的 `FakeFolder`、`FakeProgram`（[testing.md](testing.md) 4.1）。

## 7　以后再做

- 文件夹里有变化时通知；
- 一边运行一边读输出，和正在运行的程序对话；
- 放行单个文件。
