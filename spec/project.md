# X 语言规范 · 改自己的项目

版本：v0.1（2026-12-22，排期 I2，design/ide-mvp.md 的 e 项）。同日按需求单 048 的回单补充第 3、4 节的细节。

应用要自己迭代，就得读写自己的源码，再检查、测试、编译，最后换上新版本（types.md 8.6、8.7）。本文规定线怎样做这些事，以及宿主要保证什么。标准库模块是 `std.project`，源码 `std/x/project.x`。

## 1　要点

- **项目是一种依赖。** 线写 `need app: project.Project@1`，由宿主提供。做法和 `net.Http` 一样（net.md 第 2 节）。
- **只能动一个目录里的源码。** 宿主启动时指明哪根线能用、对应哪个项目目录，默认谁都不能用。
- **不能启动别的程序。** 检查、测试、编译由宿主启动 `x` 来做，线只能选做哪一件。
- **编译和换线是两件事。** 编译只得到新镜像，换不换、能不能换，仍按 types.md 8.6、8.7 的规则。

## 2　接口

```x
use std.project

/// 主控线。
strand Main @1 {
    need app: project.Project@1

    /// 改一个文件，返回编译器报告的问题。
    /// path: 文件
    /// text: 新的全文
    tool edit(path: String, text: String) -> Result[List[project.Problem], project.ProjectErr] uses fire {
        const old = app.read(path)?
        fire app.write([project.Change.edit(path: path, old: old, text: text)])?
            compensate none
        return app.check()
    }
}
```

| 成员 | 说明 |
|---|---|
| `list()` | 能读写的文件（第 3 节），按路径排序。每个有 `path`、`size`、`rev` |
| `read(path)` | 一个文件的 `text` 和 `rev` |
| `write(changes)` | 改几个文件，`uses fire`。要么都改，要么都不改 |
| `check()` | 同 `x check`，返回 `List[Problem]` |
| `run_tests()` | 同 `x test`，返回 `Tested`：`problems`、`passed`、`failures` |
| `build()` | 同 `x build`，返回 `Built`：`problems`、`images` |

- **源码写错、测试没通过是结果，不是失败。** `check`、`run_tests`、`build` 照常返回 `ok(...)`，问题在 `problems`、`failures` 里。`ProjectErr` 只表示事情没做成。
- **判断通过没有**：`project.has_errors(problems)`、`tested.is_ok()`。`problem.text()` 把一个问题写成 `x check` 那样的文字，可以直接发给模型。
- **`rev` 防止互相覆盖。** 它由内容算出，内容相同就相同。改、删一个文件要带上读到的 `rev`；文件在这期间被人或别的程序改过，`write` 返回 `stale(path)`，重新读一次再改。`Change.create`、`Change.edit`、`Change.remove` 会填好它。
- **写文件撤不回来**，所以要写 `fire`。想在失败时改回去，先记下旧内容，再写一次（示例 [`self_update`](examples/self_update/main.x)）。
- 每个成员都是等待点，等的时候这根线照常让出执行权。这次调用被取消时，宿主结束正在运行的 `x`；`write` 已经开始就写完。

## 3　路径和能读写的文件

- 路径相对于项目目录，用 `/` 分隔，例如 `shop/cart.x`。绝对路径、`..`、空的段、反斜杠、冒号，以及以 `.` 开头的段，都是 `bad_path`。
- 路径里有符号链接（Windows 上还有目录联接）的，不管指到哪里都是 `bad_path`，`list` 也不列出。只查"有没有指到外面"的话，查完到动手之间链接可能被换掉。
- 换个系统就打不开的名字也是 `bad_path`：含有 `<>:"|?*` 或控制字符，以点或空格结尾，`con`、`nul`、`com1` 之类的设备名；一次 `write` 里只差大小写的两个路径；Windows 上大小写和磁盘上不同的路径。
- 能读写的只有这几种：`x.pack`，和扩展名是 `.x`、`.md`、`.txt`、`.json` 的文件。别的文件 `list` 不列出，读写是 `bad_path`。`x.lock` 由 `x` 自己维护，`build` 目录和宿主放镜像的目录也不列出。
- 文件是 UTF-8 文本，否则是 `not_text`；每个最多 1 MiB，超过是 `too_large`。超过的文件 `list` 仍然列出，`rev` 是空字符串。
- 读到的换行都是 `\n`。改一个原来用 `\r\n` 的文件，写回去仍然是 `\r\n`；新文件用 `\n`。
- `write` 需要的目录会自动建好。同一个文件在一次 `write` 里写了两次，是 `bad_path`。

## 4　宿主的保证（Codex）

- **谁能用**：启动参数写明哪根线的哪个键对应哪个目录。没有写明的线，和没有提供方一样处理：必需的依赖不激活，`optional` 的不进入 `during`。别的线 `give` 了 `Project@1` 时用那根线，规则同 `net.Http`。
- **新版本多要了这个依赖，算权限变多**，换线时宿主可以要求人同意（types.md 8.7）。
- **同一个项目一次只做一件事**，后来的调用排队。所以检查、编译看到的源码不会只改了一半。
- **`write` 不留半份**：先检查全部路径和 `rev`，再写临时文件，最后逐个改名；中途出错就把已经改的恢复。
- **编译不覆盖旧镜像**：每次编译的镜像放在新的位置，正在用的、以后要退回去的版本不受影响。`Image.path` 可以原样交给 `reweave`。旧镜像不自动删：宿主不知道以后要退回哪一版。
- **放行项目不等于放行换线**：换上新版本另外要有换线的许可（types.md 8.6、8.7）。这样可以只让应用改源码，不让它自己换上去。
- **不联网**：没有下载过的 git 依赖不去下载。`check`、`run_tests` 得到一条 X0151 的 `Problem`，`build` 返回 `failed(原因)`。`x.pack` 的本地依赖（包括依赖的依赖）要在项目目录里面，否则返回 `denied(路径)`。
- **时限**：`check` 1 分钟，`run_tests`、`build` 各 5 分钟，超过就结束 `x` 和它启动的进程，返回 `timeout`。
- **数量**：`problems` 最多 500 条，错误排在警告前面；`failures` 最多 100 个。一段文字（问题、失败的说明）最多 64 KiB，超过的截断。

## 5　宿主怎样调用 `x`

工作目录是项目目录，命令如下，标准输出每行一个 JSON：

| 成员 | 命令 |
|---|---|
| `check` | `x check . --json` |
| `run_tests` | `x test . --json` |
| `build` | `x build . --offline --json --out 新目录` |

| 行 | 变成 |
|---|---|
| 有 `"code"` | 一个 `Problem`（格式见 diagnostics.md 第 1 节）。`severity` 是 `"warning"` 时 `warning` 为 `true` |
| 有 `"test"` | `status` 是 `pass` 的计入 `passed`；`fail`、`skip` 是一个 `Failure`，`name`、`file`、`line` 照抄，`text` 取 `"text"` |
| 有 `"snapshot"` | 一个 `Failure`：`name` 是 `工具说明`，`file` 是快照文件，`line` 是 1，`text` 取 `"text"` |
| 有 `"image"` | 一个 `Image`：`name` 取 `"image"`。另有 `"net"`、`"keys"`、`"listen"`、`"needs"` 四个列表，是这根线要连的地址、要用的 key 的名字、监听的地址（xir.md 6.4），以及要用户放行的文件夹和程序（fs.md 第 4 节），给启动它的程序决定放行什么，这里不用 |
| 有 `"failed"` | 后端编译失败：整个调用返回 `failed(message)` |

退出码只有在没读到任何能解释它的行时才看：不是 0，又没有错误、没通过的测试，就返回 `failed(标准错误的最后几行)`。

**工具说明的快照**（testing.md 6.1）：项目里有快照、工具又改了时，测试算没通过。确定要改，就用 `write` 删掉快照文件。

## 6　测试

测试宿主不提供 `Project`。测试里织入一根 `give app: project.Project@1` 的假线，用内存里的文件代替，示例是 [`self_update/main_test.x`](examples/self_update/main_test.x)。

## 7　以后再做

- 改动的历史和退回到某一版源码；
- 下载新的 git 依赖（要人同意）；
- 只运行指定的测试，边运行边报告进度。
