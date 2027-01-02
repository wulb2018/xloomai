# 从头搭一个应用

目录：1 先想清楚 · 2 包的样子 · 3 常驻任务 · 4 编译和运行 · 5 让应用自己改自己、装插件 · 6 拆成几个包 · 7 放在两台机器上

## 1　先想清楚

动手之前回答四个问题：

1. **和外界打什么交道？** 每一种包成一个接口：模型、网站、消息服务。能通到外面的有：网络（`net`）、用户放行的文件夹（`fs.Folder`）和程序（`process.Program`）、共享内存（`membrane`）、自己的源码（`project`）。读环境变量、打开任意路径、自己弹窗口都做不到，要如实告诉用户。哪些接口能直接用，见 SKILL.md 第 7 节。
2. **有几根线？** 一个职责一根。通常是：一根放业务和工具，每种外部服务各一根“适配”的线。纯计算写成普通函数，不要写成线。
3. **状态放哪里？** 要保留的放 `keep`，临时的放 `var`。启动时写了 `--state 目录`，`keep` 关掉再开还在；没写就没了。一起变的数据放在同一根线里，不放 key、图片和很大的内容。
4. **给模型和用户哪些工具？** 每个工具做一件事，名字是动词，参数限制好范围，`///` 写清什么时候用、返回什么。

先写接口和记录，再写测试里的假提供方，再写业务线，最后写真正联网的适配线。这样大部分代码不联网就能测。

## 2　包的样子

```text
reminder/
  x.pack            包名、版本、权限
  reminder.x        业务
  reminder_test.x   测试
```

`x.pack` 里包名、目录名都用小写加下划线。同一目录的 `.x` 文件是一个模块，互相可见；子目录是子模块，用 `use 包名.子目录` 引入，只能用里面写了 `pub` 的。`x.lock` 和 `build` 目录是自动生成的，不要手写。

## 3　常驻任务

定时做事，写一个一直循环的工具，由宿主启动时让它常驻。等待时别的工具照常能用。

```pack reminder/x.pack
pack reminder @0.1.0
```

```x reminder/reminder.x
use std.time

/// 一条提醒。
pub record Reminder {
    /// 提醒的内容。
    body: String
    /// 什么时候提醒，1970 年以来的毫秒数。
    at_ms: I64
}

/// 发出提醒的地方。
pub interface Notifier @1 {
    /// 发一条。
    /// body: 内容
    fn notify(body: String) uses fire
}

/// 把提醒写进日志。以后可以换成发消息的线。
strand LogNotifier @1 {
    /// 发出提醒的地方。
    give notifier: Notifier@1

    weave {
        provide notifier = self
    }

    fn notify(body: String) uses fire {
        log("提醒：\{body}")
    }
}

/// 提醒：到时间就发出去。
strand Reminders @1 {
    need notifier: Notifier@1
    keep waiting: List[Reminder] = []

    /// 过一段时间提醒我。
    /// body: 提醒的内容
    /// minutes: 几分钟以后
    tool remind(body: String len 1..=200, minutes: I64 in 1..=10_080) {
        const at_ms = time.unix_ms(time.now()) + (minutes * 60_000)
        waiting.push(copy(Reminder { body: body, at_ms: at_ms }))
    }

    /// 还有哪些没到时间的提醒。
    tool list() -> List[Reminder] {
        return waiting
    }

    /// 一直运行，每秒看一次有没有到时间的提醒。由宿主启动，不用手动调用。
    tool serve() uses fire {
        while true {
            fire send_due()
                compensate none
            wait 1s
        }
    }

    /// 发出所有到时间的提醒，返回发了几条。
    tool send_due() -> I64 uses fire {
        const now_ms = time.unix_ms(time.now())
        // 先从表里拿走再发：发的时候要等，等待期间别的调用可能会改这张表。
        const due = waiting.filter(|r| r.at_ms <= now_ms)
        set waiting = copy(waiting.filter(|r| r.at_ms > now_ms))
        for r in due {
            fire notifier.notify(r.body)
                compensate none
        }
        return due.len()
    }
}
```

```x reminder/reminder_test.x
/// 假的：记下发过什么。
strand FakeNotifier @1 {
    /// 发出提醒的地方。
    give notifier: Notifier@1
    var sent: List[String] = []

    weave {
        provide notifier = self
    }

    fn notify(body: String) uses fire {
        sent.push(copy(body))
    }

    /// 发过的内容。
    tool all() -> List[String] {
        return sent
    }
}

test "只发到时间的" {
    const fake = weave FakeNotifier
    const r = weave Reminders
    r.remind(body: "喝水", minutes: 30)
    r.remind(body: "开会", minutes: 5)
    wait 6min
    const n = fire r.send_due()
        compensate none
    expect n == 1
    expect fake.all() == ["开会"]
    expect r.list().map(|x| x.body) == ["喝水"]
}
```

一直不返回的工具不能在测试里直接调用，否则测试永远结束不了。把循环里的一步写成单独的工具（这里是 `send_due`），测那一步。

## 4　编译和运行

```text
x run reminder remind body=喝水 minutes=1
x run reminder --keep-tool serve
```

- 写了工具就调用一次，结果打印到标准输出；没有写就一直运行，从标准输入一行读一个命令（`remind body="喝 水" minutes=1`），写 `exit` 退出。几根线有同名的工具时写 `线名.工具`。
- 值按参数的类型转换，不用写 JSON：文字原样写，列表和记录写成 JSON（`tags=["a","b"]`）。一整个 JSON 对象也行：`remind {"body": "喝水", "minutes": 1}`。
- 返回 `Preview` 的工具先打印草稿，再问同不同意。在脚本里没有人回答，算不同意；加上 `--yes` 才直接执行。
- 退出码：0 做成了；1 源码有错误、工具返回 `err`、没有同意、启动不了；2 命令写错了。给程序读结果时加 `--json`，标准输出只有结果，日志在标准错误。
- `missing dependency 键`：没有线 `give` 同名的键，或者这个接口宿主没有自带（SKILL.md 第 7 节），或者还没有放行。
- Windows 上的命令行程序在 `x.pack` 写好 `start` 后，用 `x build 目录 --exe 文件` 做成独立程序。放行选项写在这条命令里。把程序文件和生成的许可声明一起交给对方，对方不用安装 X。
- 要部署编译好的程序时：`x build reminder --out build`，每根线一个 `包名.线名.xs`，再运行 `xhost 选项 build/reminder.LogNotifier.xs build/reminder.Reminders.xs --keep-tool 2.serve --serve`。这里放行的选项写在镜像**前面**，工具写成“编号.工具”，编号是镜像的先后。对方只要有 `xhost`，不用装 `x`；同一份 `.xs` 在 Windows 和 Linux 上都能用。`.xs` 和旁边的 `.tools.json` 是同一次编译的一对：一起复制，不要手改，对不上时宿主拒绝调用工具，重新运行 `x build` 就好。`xhost` 和 `x` 要用同一个版本。
- **权限默认全部拒绝**，`x.pack` 里写了还不够，启动时要再放行一次。`x run` 会列出还没有放行的。选项：

| 选项 | 放行什么 |
|---|---|
| `--allow-net api.example.com:443` | 能连的地址 |
| `--allow-key chat.Anthropic=model` | 哪根线能用哪个 key。key 先由用户自己存：`xhost key set model --to api.anthropic.com` |
| `--listen 127.0.0.1:8080=127.0.0.1:9000` | 换一个监听地址 |
| `--allow-read notes.Notes.notes=D:\笔记`、`--allow-write …` | 哪根线的哪个键能看、能改哪个文件夹（`files.md`） |
| `--allow-program photos.History.git=程序的完整路径` | 哪根线能运行哪个程序（`files.md`） |
| `--allow-insert 应用的全名=目录` | 装这个目录里的插件（第 5 节） |
| `--allow-reweave 目录`、`--allow-manage 线全名.键=目录` | 换成新版本 |
| `--allow-project 线全名.键=项目目录` | 读写这个项目的源码，并检查、测试、编译（第 5 节） |

`--state 目录` 不是放行，是把 `keep` 存在这个目录里：改动以后马上存，下次用同一个目录启动就接着用。改了 `keep` 的类型要写 `migrate`，不然这根线启动不了，存着的数据不动。`--versions 文件` 记下换过的版本、装过的插件，下次接着用。

单独用 `xhost` 时还有：`--wait-ms 毫秒` 等线启动；`--tools` 列出工具；`--call-json '1.工具={...}'` 调用；`--approve 草稿号`、`--discard 草稿号`；`--replace 编号 新的.xs`、`--remove 编号`；`--serve-ms 毫秒`。

存 key 要用户自己在终端里做，不要向用户要 key，也不要替用户运行这条命令。

## 5　让应用自己改自己

用户要求“应用能自己修改、升级自己”时用这个结构：**主控线**一直开着，负责改源码、测试、编译、换线；**干活的线**放全部功能，换的只是它。主控线尽量短，写好以后就不要再改。

- 主控线 `need app: project.Project@1`，由宿主提供，只能读写宿主指定的项目目录。
- 它对干活的线是可选依赖：`need work: Work@1 optional`，这样换线时主控线自己不用停。
- 先测试、编译，通过了才换：`reweave { replace work with 镜像路径 }`，要写 `uses reweave`。没通过就把源码改回去，并把错误原样发回给模型。
- 不能在处理 HTTP 请求的 `handle` 里换线，会得到 `conflict`。先答复请求，再由常驻的工具去换。

```pack evolve/x.pack
pack evolve @0.1.0
```

```x evolve/worker.x
/// 应用的功能。
pub interface Work @1 {
    /// 回答一句话。
    /// input: 收到的话
    fn reply(input: String) -> String
}

/// 干活的线：应用的功能都写在这里。
strand Worker @1 {
    /// 应用的功能。
    give work: Work@1

    weave {
        provide work = self
    }

    fn reply(input: String) -> String {
        return "收到：\{input}"
    }
}
```

```x evolve/main.x
use std.project

/// 主控线：改源码，换上新版本。
strand Main @1 {
    need app: project.Project@1
    need work: Work@1 optional

    /// 读一个源文件。
    /// path: 文件，例如 `worker.x`
    tool read(path: String) -> Result[String, project.ProjectErr] {
        return ok(app.read(path)?.text)
    }

    /// 换掉一个源文件的全文。测试没通过就改回去；通过了就编译，换上新版本。返回结果的说明。
    /// path: 文件，例如 `worker.x`
    /// content: 新的全文
    tool update(
        path: String,
        content: String,
    ) -> Result[String, project.ProjectErr] uses fire, reweave {
        const old = app.read(path)?
        fire app.write([project.Change.edit(path: path, old: old, text: content)])?
            compensate none
        const tested = app.run_tests()?
        if not tested.is_ok() {
            const now = app.read(path)?
            fire app.write([project.Change.edit(path: path, old: now, text: old.text)])?
                compensate none
            return ok("没有通过，已经改回去：\n\{explain(tested)}")
        }
        const built = app.build()?
        const image = built.image("evolve.Worker") else {
            return ok("没有编译出干活的线")
        }
        const swapped = reweave {
            replace work with image
        }
        return ok(match swapped {
            ok(_) => "换好了"
            err(why) => "源码已经改好，但没有换上：\{why}"
        })
    }
}

/// 把没通过的地方写成一段文字，可以直接发给模型。
fn explain(t: project.Tested) -> String {
    var out = ""
    for p in t.problems {
        set out = "\{out}\{p.text()}\n"
    }
    for f in t.failures {
        set out = "\{out}\{f.file}:\{f.line}: \{f.name}\n\{f.text}\n"
    }
    return out
}
```

`std.project` 的 `Project@1`：

| 成员 | 说明 |
|---|---|
| `list()` | `List[Entry]`，每个有 `path`、`size`、`rev` |
| `read(path)` | `Source`：`text`、`rev` |
| `write(changes)` | `uses fire`。改动用 `Change.create(path: p, text: t)`、`Change.edit(path: p, old: 读到的, text: t)`、`Change.remove(path: p, old: 读到的)` 构造。几处改动要么都做，要么都不做 |
| `check()` | `List[Problem]`，用 `project.has_errors(problems)` 判断；`problem.text()` 是可以发给模型的文字 |
| `run_tests()` | `Tested`：`problems`、`passed`、`failures`、`is_ok()` |
| `build()` | `Built`：`problems`、`images`、`image("包名.线名")` |

`Problem` 有 `file`、`line`、`col`、`code`、`warning`、`message`、`hint`、`fix`（`Option[Fix]`：`line`、`col`、`len`、`replace`，可以直接套用）；`Failure` 有 `name`、`file`、`line`、`text`；`Image` 有 `name`、`path`。

全都返回 `Result[..., project.ProjectErr]`。`stale` 表示文件读过以后又被人改了，重新读一次再改。能读写的只有 `x.pack` 和 `.x`、`.md`、`.txt`、`.json` 文件。

运行这样的应用要放行两次，改源码是一次，换上新版本是另一次。每次编译的镜像放在项目的 `build` 目录里：

```text
xhost --allow-project evolve.Main.app=项目目录 --allow-manage evolve.Main.work=项目目录/build 旧镜像目录/evolve.Worker.xs 旧镜像目录/evolve.Main.xs --serve
```

**`reweave` 的结果**是 `Result[Unit, upgrade.Refused]`，要写出这个类型时 `use std.upgrade`。`Refused` 的分支：`denied`（宿主没放行）、`missing`、`bad_image(reason)`、`conflict(reason)`、`busy`、`failed(reason)`（新版本没起来，已退回）、`rejected`（权限变多，用户没同意）。直接 `"\{why}"` 就能显示。

线也可以换掉自己：`reweave { replace self with 路径 }`，这次调用结束以后才换，失败的原因用 `upgrade.last_failure()` 读。优先用主控线换干活的线的结构，出了错还有人能处理。

改了 `keep` 的类型，要写 `migrate` 才换得上，见 `strands.md` 第 8 节。

**装插件**：`reweave { insert 路径 }` 装上一根新的线，`reweave { retire 全名 }` 拆掉自己装的线，后面都是 `String`，结果和换线一样。`upgrade.inserted()` 是自己装过、现在还在的线的全名。换插件的版本，把两行写在同一个块里。用户启动时要写 `--allow-insert 应用的全名=插件目录`，没写就得到 `denied`；再加 `--versions 文件`，关掉再开时插件自动装回来。插件放在自己的包里单独编译，不要和应用一起交给 `x run`，那样它一开始就在运行。

几个插件提供同一个接口（几种导出格式、几个数据来源），应用挨个调用：应用写 `need formats: Format@1 many`，插件写 `give format: Format@1 many`，各个插件的键可以重名。应用里只能写 `for f in formats { ... f.成员(...) ... }`，`f` 不能存起来，也不能调用 `act`；一个插件都没有时循环不执行。先装的在前；循环做完以前，正在用的插件不会被拆掉或者换掉，所以循环里不要长时间等待。

## 6　拆成几个包

**同一个包里先分目录。** 每个直接放着 `.x` 的子目录是一个模块，目录名用小写加下划线。用别的目录里的东西：`use 包名.目录名`，再写 `目录名.名字`，只能用写了 `pub` 的。不能给别的模块的类型加方法。

几个应用共用的代码才值得单独成包。在 `x.pack` 里写依赖，路径相对于本包的目录：

```text
depend tools_common @1.0 from path "../tools_common"
depend web_kit @0.3 from git "https://example.com/web_kit.git" tag "v0.3.0"
```

- `depend` 后面的名字要和那个包 `x.pack` 里的名字一样。git 地址后面可以写 `tag`、`branch` 或 `rev`，选一个。没有公共的包仓库，不要编造包名和地址。
- `@1.0`：主版本号相同，并且不低于它。主版本号是 0 时，次版本号也要相同。
- git 依赖由 `x build` 下载并写 `x.lock`；`x check` 不联网，找不到时报 X0151，先运行一次 `x build`。`x.lock` 要提交，`.x/`、`build/` 不提交。
- 然后 `use tools_common`，用 `tools_common.名字`。
- 依赖要联网、用 key，由根包授予：`allow net "api.example.com:443" for tools_common`、`allow key "model" for tools_common`。依赖自己写的不生效。
- `x.pack` 只有 `pack`、`depend`、`allow net`、`allow key`、`listen`、`start` 这几种行，`//` 注释要独占一行。

## 7　放在两台机器上

接口的版本号后面写 `remote`，提供它的线就可以在另一台机器上，使用它的线一个字也不用改：

```x
/// 没查到的原因。
pub choice FindErr {
    /// 查询写错了。
    bad_query(reason: String)
}

/// 查书的服务。
pub interface Books @1 remote {
    /// 书名里带这段文字的书。
    fn find(word: String len 1..=50) -> Result[List[String], FindErr]
}

/// 查书的人用的线。
strand Reader @1 {
    need books: Books@1

    /// 查书。
    /// word: 书名里的一段文字
    tool search(word: String len 1..=50) -> Result[List[String], FindErr] {
        return books.find(word)
    }
}
```

- 成员只能是 `fn`，可以 `uses fire`，不能是 `act` 或 `uses pay`（X0490）。类型里不能有 `Preview`（X0491）。范围和长度限制只能写在参数的最外层，不能写在返回值、记录的字段、列表的元素上（X0492）；里面的值在提供方的函数里检查，返回 `err`。
- 连接断开等于依赖离开：正在进行的调用取消，必需它的线停用，连上再激活。**宿主不自动重试**，也不知道对方做没做，所以 `uses fire` 的成员带一个编号参数，让对方去重。远端可能不在时用 `optional` 和 `during`。
- 不改版本号能做的改动：接口末尾加函数，记录和分支的末尾加 `Option` 字段。
- 接口和它用到的类型放进一个双方都依赖的包，不要用单文件。
- 不用写 `allow net`，在哪台机器由部署的人写在命令里。本机试用（两个终端）：

```text
xhost --rpc-loopback build/library.Shelf.xs --rpc-export 1.books=127.0.0.1:17950 --serve-ms 60000
xhost --rpc-loopback --wait-ms 2000 build/library.Reader.xs --rpc-connect 1.books=127.0.0.1:17950 --call-json '1.search={"word":"猫"}'
```

`x run` 没有这几个选项。跨机器时去掉 `--rpc-loopback`，改用 TLS 证书和令牌，怎样配置见[传输说明](../../../runtime/remote/README.md)。证书和令牌由用户自己准备，不要写进源码。
