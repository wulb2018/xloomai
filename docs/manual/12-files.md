# 12　文件和程序

## 一个依赖就是一个文件夹

X 的程序不能随便打开电脑上的文件。它在线里写下"我要一个文件夹"，由你决定给哪一个：

```x
use std.fs

/// 相册。
strand Album @1 {
    need photos: fs.Folder@1

    /// 有几张照片。
    tool count() -> Result[I64, fs.FsErr] {
        var found = 0
        for e in photos.list("")? {
            if e.extension() == "jpg" {
                set found = found + 1
            }
        }
        return ok(found)
    }

    /// 写一份说明，放在相册里。
    /// about: 说明
    tool describe(about: String) -> Result[Unit, fs.FsErr] uses fire {
        fire photos.write(path: "说明.txt", data: about.bytes())?
            compensate none
        return ok(())
    }
}
```

- `need photos: fs.Folder@1`：`photos` 就是你给的那个文件夹。代码里的路径都从它开始算，例如 `2026/海边.jpg`，出不去。
- 还没有给的时候，这根线先等着，它的工具用不了，别的线照常工作。给了以后马上就能用。
- 写文件撤不回来，所以用 [`fire`](06-effects.md)。`remove` 是放进回收站，不会直接删掉。
- 名字以 `.` 开头的文件、指到别处的链接，它看不到。

要两个文件夹，就写两个 `need`。

这些都能做，标 * 的会改动文件，要写 `fire`：

| 写法 | 作用 |
|---|---|
| `list(路径)` | 列出里面的东西，空文字是文件夹自己 |
| `about(路径)` | 一个文件的大小和修改时间 |
| `read_text(路径)` | 读文字，最多 16 MiB |
| `read(path: p, start: a, len: n)` | 读一段，一次最多 4 MiB |
| `write(path: p, data: d)` * | 整个换掉，没有就新建 |
| `append(path: p, data: d)` * | 接在末尾 |
| `make_folder(路径)` * | 建文件夹 |
| `rename(path: p, to: q)` * | 移动、改名，不会盖掉已有的 |
| `remove(路径)` * | 放进回收站 |
| `place()`、`can_write()` | 它在电脑上的位置，能不能改 |

要盖掉或者删掉用户的东西，先给他看一眼，用[先看草稿](06-effects.md)的办法。

## 怎样给它

用 IDE 做的软件，点里面的按钮，会弹出系统的选文件夹窗口。标题和按钮写着它要的是"只能看"还是"能看也能改"。你选过以后就记住了，下次打开不用再选；电脑里放密码和系统文件的地方、整个磁盘，选了也不给。

在终端里运行时写在参数里：

```text
x run album --allow-read album.Album.photos=D:\照片
```

`--allow-read` 只能看，`--allow-write` 能看也能改。等号左边是"包名.线名.依赖的名字"。

## 需要知道文件操作为什么失败时

需要区分“用户只允许读取”和“操作系统拒绝访问”时，使用支持 `system.Folder@1` 的宿主。文件夹授权方式和成功返回值不变。下面这根线把错误直接交给调用者。

```x
use std.system

/// 查看笔记。
strand Notes @1 {
    need notes: system.Folder@1

    /// 读首页。
    tool home() -> Result[String, system.SystemErr] {
        return notes.read_text("首页.txt")
    }
}
```

`system.Folder@1` 和下一节的 `system.Readers@1`，`x run` 和 `xhost` 都自带。先看 `kind`，例如缺文件是 `not_found`。同样是 `permission_denied`，`origin` 为 `policy` 时应检查放行范围，`os` 时应检查系统权限。只有 `raw` 是 `present` 时才有可读的错误域和数值。不要根据消息文字猜码，也不要因为出现错误就重新追加内容。

旧项目可继续使用 `fs.Folder@1`。用 `system.from_fs` 转换旧错误时，拿不到之前没有记录的系统码。见[报错字段](14-system.md)和[可运行示例](../../spec/examples/folder_errors.x)。

## 文件改名后继续读

如果要分段读取一个可能被改名的文件，用 `system.Readers@1`。下面先保留本次读取的结果，再关闭读取器。即使读取返回错误也能执行关闭。

```x
use std.system

/// 读取文件开头。
strand Header @1 {
    need files: system.Readers@1

    /// 最多读取八个字节。
    tool first() -> Result[system.ReadChunk, system.SystemErr] {
        resource f = files.open("sample.bin")?
        const part = files.read(id: f, len: 8)
        files.close(f)
        return part
    }
}
```

成功值的 `data` 是字节，`eof` 表示这次观察到了末尾。读满八字节时可能恰好到末尾，要再读才能确认。顺序位置只在读取成功交付时推进。用 `files.position(f)` 查位置，`files.set_position(id: f, start: 0)` 回到开头。若只想查看指定部分而不改变位置，见[按位置取样](../../spec/examples/file_reader.x)。每次最多读 4 MiB。不要把编号交给其它依赖。

## 为自己的接口声明资源

在版本号后写 `resource`，例如 `interface Counters @1 resource`。先声明区分类型 `Ticket`，以 I64 为底层。让 `open` 返回 `Result[Ticket, String]`，其它成员的第一个参数写 `id: Ticket`。`close` 只收这个参数，直接结束会话。不要把编号包装到返回的记录或错误里。见[完整例子](../../spec/examples/resource_provider.x)。

调用方写 `resource handle = counters.open()?`，用 `counters.current(handle)` 借用，最后单独执行 `counters.close(handle)`。编译器会阻止把这个局部引用传给其它依赖。提供方仍须校验编号并处理调用取消。

## 运行别的程序

`std.process` 用同样的办法运行你装好的程序：线里写 `need git: process.Program@1`，你决定 `git` 是哪个程序。它只能运行这一个，也不经过命令行。它运行起来有你自己的权限，信得过才给。

用 IDE 做软件时，智能体会先问你可不可以用这个程序。在终端里写在参数里，要写完整的路径：

```text
x run photos --allow-program photos.History.git="C:\Program Files\Git\cmd\git.exe"
```

- 参数一项一个，写成列表，里面有空格也不用处理。程序说自己失败了，是结果里的 `code` 不为 0，不是 `err`。
- 输出每一路最多留 16 MiB。要在某个文件夹里运行，那个文件夹也要放行给同一根线。
- 名字里有 `KEY`、`TOKEN`、`SECRET`、`PASSWORD` 的环境变量不会传给它。

限定的时间到了、软件关掉了，它启动的程序也一起结束。Windows 上只能给 `.exe` 和 `.com`。

## 判断程序有没有启动

使用支持 `system.Program@1` 的提供方时，可以把“程序报告失败”和“没有启动成功”分别处理。下面的工具只报告终态，程序输出留在线里。

```x
use std.process
use std.system

/// 查询受信程序的版本命令能否正常运行。
strand Version @1 {
    need app: system.Program@1

    /// 执行一次 --version，报告退出状态或调用失败的原因。
    tool status() -> Result[system.ExitStatus, system.ProcessFailure] uses fire {
        const result = fire app.run(process.Call.of(["--version"]))
            compensate none
        const output = result?
        return ok(output.status)
    }
}
```

`ok(exited(137))` 表示程序以 137 退出。`ok(signaled(9))` 表示观察到信号 9。不能通过减去 128 把前者解释成后者。需要判断命令成功时，用 `output.is_ok()`，它只接受退出码 0。

调用失败时，`cause` 说明原因，`phase` 说明在哪一步，`state` 说明是否启动。时限为零时程序没有启动。运行中超时，即使程序已经被收回，它也可能写过文件，不能自动再跑一次。旧宿主可继续使用 `process.Program@1`。

全部的规则见 [`spec/fs.md`](../../spec/fs.md)，大一点的例子是 [`spec/examples/album`](../../spec/examples/album/main.x)。
