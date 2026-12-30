# 读写电脑上的文件，运行程序

目录：1 一个依赖就是一个文件夹 · 2 例子 · 3 `fs.Folder` 的成员 · 4 路径 · 5 运行程序 · 6 启动时放行

## 1　一个依赖就是一个文件夹

线写 `need photos: fs.Folder@1`，用户放行 `D:\照片`，`photos` 就是 `D:\照片`。碰不到别的地方，没有"打开任意路径"的函数。**放行哪个文件夹由用户定，代码里不写死路径。** 要两个文件夹就写两个依赖。

用户没放行以前，这根线不激活，它的工具都用不了；放行以后马上激活。所以**把用文件夹的工具单独放在一根线里**，不靠文件夹的数据和工具放在别的线里，它们照常能用。

写成 `need photos: fs.Folder@1 optional` 时线总是激活的，但是只能在 `during photos { }` 里用它，工具里用不了，一般不这样写。

## 2　例子

```x
use std.fs

/// 用户的笔记，一条一个文本文件。
strand Notes @1 {
    need notes: fs.Folder@1

    /// 所有笔记的名字，包括里面的文件夹。
    tool names() -> Result[List[String], fs.FsErr] {
        var folders = [""]
        var found: List[String] = []
        var next = 0
        while next < folders.len() {
            const here = folders.get(next).unwrap_or("")
            set next = next + 1
            for e in notes.list(here)? {
                if e.is_folder {
                    folders.push(e.path)
                } else if e.extension() == "txt" {
                    found.push(e.path)
                }
            }
        }
        return ok(found)
    }

    /// 读一条笔记。
    /// name: 名字，例如 `2026/买菜.txt`
    tool read(name: String) -> Result[String, fs.FsErr] {
        return ok(notes.read_text(name)?)
    }

    /// 写一条笔记，已经有的整个换掉。
    /// name: 名字，例如 `2026/买菜.txt`
    /// body: 内容
    tool save(name: String, body: String) -> Result[Unit, fs.FsErr] uses fire {
        fire notes.write(path: name, data: body.bytes())?
            compensate none
        return ok(())
    }
}

/// 出错时给用户看的话。
fn tell(e: fs.FsErr) -> String {
    return match e {
        missing(path) => "没有 \{path}"
        exists(path) => "已经有 \{path} 了"
        denied(path) => "不能动 \{path}，可能只放行了读"
        not_text(path) => "\{path} 不是文字"
        too_large(path) => "\{path} 太大"
        busy(path) => "别的程序正在用 \{path}"
        bad_path(path) => "名字 \{path} 不能用"
        wrong_kind(path) => "\{path} 不是要的那种"
        failed(reason) => reason
    }
}
```

改动都撤不回来，所以签名写 `uses fire`，调用写 `fire`。真的要覆盖或者删掉用户的东西以前，先让他看一眼（返回 `Preview`，见 `strands.md`），或者在界面里确认。

## 3　`fs.Folder` 的成员

| 成员 | 结果 | 说明 |
|---|---|---|
| `list(path)` | `Result[List[fs.Entry], FsErr]` | 直接在里面的，按路径排序。空字符串是文件夹自己 |
| `about(path)` | `Result[fs.Entry, FsErr]` | 一个文件或者文件夹 |
| `read_text(path)` | `Result[String, FsErr]` | UTF-8 文本，最多 16 MiB |
| `read(path:, start:, len:)` | `Result[Bytes, FsErr]` | 一段内容，一次最多 4 MiB，到末尾返回空的 |
| `write(path:, data:)` [fire] | `Result[Unit, FsErr]` | 整个换掉，没有就新建，文件夹自动建好 |
| `append(path:, data:)` [fire] | `Result[Unit, FsErr]` | 接在末尾 |
| `make_folder(path)` [fire] | `Result[Unit, FsErr]` | 已经有了也算做成 |
| `rename(path:, to:)` [fire] | `Result[Unit, FsErr]` | 移动、改名。不会盖掉已有的 |
| `remove(path)` [fire] | `Result[Unit, FsErr]` | 放进回收站 |
| `place()` | `String` | 在电脑上的完整路径，只用来给人看 |
| `can_write()` | `Bool` | 用户放行了写没有 |

`fs.Entry` 的字段：`path`、`is_folder`、`size`（字节）、`modified`（`time.Instant`）；方法：`e.name()` 是最后一段，`e.extension()` 是小写的扩展名，不带点。拼路径用 `fs.join(folder: a, name: b)`。

`data` 是 `Bytes`，文字写成 `body.bytes()`。

### 3.1　需要系统错误码

使用 `use std.system` 和 `need files: system.Folder@1`。`x run` 和 `xhost` 自带，放行方式和 `fs.Folder` 一样。上表成员名、顺序、参数、`fs.Entry`、成功值、`fire` 和授权规则不变，九个 `Result` 的错误改用 `system.SystemErr`。可直接在返回该错误类型的函数中使用 `?`。`place()`、`can_write()` 仍直接返回。

同一个打开的文件要分几次读时，用 `need files: system.Readers@1`，`x run` 和 `xhost` 自带，用 `--allow-read` 放行。用 `resource f = files.open(path)?`，然后用 `files.position(f)`、`files.set_position(id: f, start: p)`、`files.read(id: f, len: n)`、`files.read_at(id: f, start: p, len: n)`，最后单独写 `files.close(f)`。`ReaderId` 只能交回原键。两种读取成功得到 `ReadChunk`，用 `data` 和 `eof`。`read_at` 不推进。读满、零长都不能证明 EOF。取消交付前不推进。

按 `kind` 和 `origin` 处理错误。`policy` 与 `os` 都可能给 `permission_denied`。`raw` 为 `present(domain, code)` 时同时保留域和码。不要把 `absent`、`not_recorded` 当作 0。操作结果不确定时不要重发。旧的 `fs.Folder@1` 和 `testing.FakeFolder` 仍给 `fs.FsErr`。`system.from_fs` 只能转换已知字段，不能恢复系统码。

## 4　路径

都相对于放行的文件夹，用 `/` 分隔，例如 `2026/海边.jpg`。绝对路径、`..`、反斜杠是 `bad_path`。名字以 `.` 开头的文件看不到，读写是 `denied`。

## 5　运行程序

```x
use std.fs
use std.process
use std.text

/// 照片的版本记录。
strand History @1 {
    need git: process.Program@1
    need photos: fs.Folder@1

    /// 最近几次改动。
    tool recent() -> Result[String, String] uses fire {
        const call = process.Call {
            args: ["log", "--oneline", "-5"],
            folder: some(photos.place()),
            input: "".bytes(),
            limit: 30s,
        }
        const done = fire git.run(call)
            compensate none
        match done {
            ok(out) => {
                if out.is_ok() {
                    return ok(text.decode_lossy(out.out))
                }
                return err(text.decode_lossy(out.err))
            }
            err(e) => {
                return err("\{e}")
            }
        }
    }
}
```

`process.Program` 有两个成员：`place()` 是它的完整路径，`run(call)` 返回 `Result[process.Output, process.ProcessErr]`，`ProcessErr` 是 `denied(reason)`、`timeout`、`failed(reason)`。一个依赖就是用户放行的一个程序，不能运行别的，也不能运行一整条命令。参数一项一个，原样交给它。最简单的写成 `process.Call.of(["--version"])`。`Output` 有 `code`、`out`、`err`、`is_cut`（输出超过 16 MiB 被截掉）；程序自己说失败是 `code` 不为 0，不是 `err`。

几条容易想错的：

- `folder` 要写完整路径，一般是 `photos.place()`，而且要在放行给**同一根线**的文件夹里，否则是 `denied`。写 `none` 时在一个空的临时文件夹里运行，结束后删掉。
- 主程序结束时，它留在后台的程序也一起结束，不能用来启动一个一直开着的程序。
- Windows 上只能放行 `.exe`、`.com`，不收 `.bat`、`.cmd`。
- 用户的电脑上可能没有装这个程序，或者装在别处，所以不要假设它一定在，运行失败时告诉用户原因。

测试使用 `std.testing` 的 `FakeFolder`、`FakeSystemFolder`、`FakeProgram`。依赖键不同可用 `weave … as 键`。测 `system.Folder@1` 时先织入 `testing.FakeFolder as storage`，再织入 `testing.FakeSystemFolder`。要模拟真实域和码，用后者的 `fail_next`。详见 [testing.md](testing.md)。

### 5.1　程序的终态和调用失败

声明 `need app: system.Program@1`，`x run` 和 `xhost` 自带，仍用 `fire app.run(process.Call.of(["--version"]))` 和补偿。返回 `Result[system.ProcessOutput, system.ProcessFailure]`。`output.status` 是 `exited(code: I64)`、`signaled(number: I32)` 或 `unknown`。不要把非零退出当作启动失败。`output.is_ok()` 只接受零退出码。`out`、`err` 是字节，`out_cut`、`err_cut` 分别表示超容量截断，`is_cut()` 合并两路。

`ProcessFailure.cause` 是 `system.SystemErr`。`phase` 为 `request`、`directory`、`launch`、`running`、`response` 或 `unknown`。`state` 区分 `not_started`、`started(status)` 和 `unknown`。已启动但未见终态用 `started(system.ExitStatus.unknown)`。不得从时限推测退出码、信号或是否可重试。测试用 `testing.FakeSystemProgram`。旧接口及放行方式不变。

## 6　启动时放行

```text
x run notes --allow-read notes.Notes.notes=D:\笔记
x run notes --allow-write notes.Notes.notes=D:\笔记
x run photos --allow-program photos.History.git="C:\Program Files\Git\cmd\git.exe"
```

写成 `线全名.键=文件夹` 或者 `线全名.键=程序的完整路径`。`--allow-read` 只能看，`--allow-write` 能看能改。放程序的文件夹不要放行写，否则线能把程序换掉。IDE 做的软件不用写这些，用户在窗口里选。
