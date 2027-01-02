# 1　开始

## X 是什么

X 是专门用来写 AI 应用的编程语言。它和常见的语言有四点不同：

1. **应用由“线”织成。** 一根线（`strand`）是一个独立的部分，例如“日程”“发消息”“问大模型”。程序运行时可以随时织入、拆出或换掉一根线，其他部分照常工作。
2. **做过的事能撤销。** 一根线拆出时，它做过的可撤销的操作（`do`）会按相反的顺序自动撤回。已经发出去的邮件、请求收不回来，这类操作要写 `fire`，并写明怎么补救。
3. **副作用写在明面上。** 撤不回来的操作要写 `fire`，花钱的操作要写 `pay` 和预算。看代码就知道哪里会产生后果。
4. **工具说明自动生成。** 给大模型用的工具（`tool`）不用另写说明，编译器根据类型和注释生成。

X 编译成机器码运行，没有虚拟机。能在 Windows 和 Linux（64 位）上运行。

**碰得到什么由你决定：** 线不能随便读写文件、联网、启动程序。你放行哪个文件夹、哪个网址、哪个程序，它就只能用那一个（第 [9](09-network.md)、[12](12-files.md) 篇）。

**现在还做不到的：** 自己弹出窗口。要有界面，可以写成网页，或者用 X 的 IDE 做成带窗口的软件。

## 安装

X 的安装包是一个压缩包，解开就能用，不用装别的东西：

| 系统 | 安装包 |
|---|---|
| Windows 10、11（64 位） | [`x-0.1.0-beta.1-windows-x64.zip`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/x-0.1.0-beta.1-windows-x64.zip) |
| Linux（x86_64，glibc 2.34 以上：Ubuntu 22.04、Debian 12 以后都行） | [`x-0.1.0-beta.1-linux-x64.tar.gz`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/x-0.1.0-beta.1-linux-x64.tar.gz) |

1. 解开，把里面的文件夹放到一个固定的地方。
2. 把这个文件夹加进 PATH，然后重新打开终端。包里的 `README.md` 写了怎么加。
3. 运行 `x --version`，看到版本号就是装好了。

在 [Releases](https://github.com/wulb2018/xloomai/releases) 下载。也可以照[仓库说明](../repository.md)从源码编译。

程序没有代码签名，Windows 第一次运行可能提示“未知的发布者”。所以只从上面的地址下载，并且先核对 SHA-256，和 [`SHA256SUMS`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/SHA256SUMS) 里的一样再解开：

```powershell
Get-FileHash .\x-0.1.0-beta.1-windows-x64.zip
```

装好以后运行 `x doctor`，它检查三个程序是不是同一个系统的。

不想写代码，只想说一句话让 AI 做软件，用 **X IDE**（[`x-ide-0.1.0-beta.1-windows-x64.zip`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/x-ide-0.1.0-beta.1-windows-x64.zip)，只有 Windows 版）。它里面已经带了 X，不用另装。上面链接的测试版是中文界面。从当前源码打包的桌面版可以在设置里切换中英文，重启生效。中文界面用 `/示例` 创建示例，用 `/运行` 打开，用 `/撤回` 撤销修改。

文件夹里有三个程序，要放在一起：

| 程序 | 用途 |
|---|---|
| `x` | 建项目、检查、排版、测试、编译、运行 |
| `xhost` | 运行编译好的线 |
| `xtest` | `x test` 用它运行测试，不用直接碰 |

编辑器插件在 `editors/` 里，装上以后，写代码时就有高亮、补全和错误提示：VS Code 和 Cursor 用 `x-lang.vsix`，IDEA、GoLand、PyCharm 等 JetBrains 的付费版 IDE 用 `xlang-intellij.zip`。装法也在包里的 `README.md`。

插件有单独更新的版本，高亮比包里带的更全，建议装这一版：[`x-lang-0.1.1.vsix`](https://github.com/wulb2018/xloomai/releases/download/editors-v0.1.1/x-lang-0.1.1.vsix)、[`xlang-intellij-0.1.1.zip`](https://github.com/wulb2018/xloomai/releases/download/editors-v0.1.1/xlang-intellij-0.1.1.zip)（[说明](https://github.com/wulb2018/xloomai/releases/tag/editors-v0.1.1)）。

改 X 本身的代码时，要装 [Rust](https://rustup.rs)，在源码目录里运行 `cargo build --release -p x -p xhost -p xtest`，得到的程序在 `target/release` 里。

## 第一个程序

`x new` 建好一个能运行的项目：

```powershell
x new hello
```

目录 `hello` 里有三个文件。里面的文字是英文的，写成中文也一样。

`x.pack` 说明这是一个包，叫什么、第几版：

```pack hello/x.pack
pack hello @0.1.0
```

`hello.x` 是程序：

```x hello/hello.x
/// Greetings.
strand Hello @1 {
    keep count: I64 = 0

    /// Greet a person.
    /// name: the name of the person
    tool greet(name: String len 1..=20) -> String {
        set count = count + 1
        return "Hello, \{name}! This is greeting number \{count}."
    }
}
```

`hello_test.x` 是测试：

```x hello/hello_test.x
test "counts the greetings" {
    const h = weave Hello
    expect h.greet("Ada") == "Hello, Ada! This is greeting number 1."
    expect h.greet("Alan") == "Hello, Alan! This is greeting number 2."
}
```

逐行看 `hello.x`：

- `/// Greetings.` 是说明。线和工具必须写说明，因为大模型要靠它判断什么时候用。
- `strand Hello @1` 是一根线，名字叫 `Hello`，第 1 版。
- `keep count: I64 = 0` 是这根线的状态：一个整数，从 0 开始。
- `tool greet(...)` 是一个工具，用户和大模型都能调用。`name` 是文字，长度 1 到 20 个字，超出范围时不会执行。
- `set count = ...` 修改状态。X 里修改任何东西都要写 `set`。
- `"\{name}"` 把值放进文字里。

## 测试和运行

```powershell
x test hello
```

```text
PASS hello/hello_test.x:1 counts the greetings
1 test: 1 passed, 0 failed
```

调用一次工具：

```powershell
x run hello greet name=Ada
```

```text
Hello, Ada! This is greeting number 1.
```

不写工具，程序就一直开着，等你一行一行地写命令：

```powershell
x run hello
```

```text
running; the tools are:
  greet name  Greet a person.
to call a tool type its name and arguments, such as greet name=…; type exit to quit
> greet Ada
Hello, Ada! This is greeting number 1.
> greet Alan
Hello, Alan! This is greeting number 2.
> exit
```

关掉以后，次数从头算。要留着，就加上 `--state 目录`，数据存在那个目录里：`x run hello --state data`。

`x run` 每次都重新编译。参数有三种写法：`name=Ada`，只写值 `Ada`（按声明的顺序），或者一整个 JSON 对象。文字以外的值写成 JSON，例如 `tags=["a","b"]`。

要把编译好的程序放到别处用，运行 `x build hello --out build`，每根线得到一个 `.xs` 文件，再用 `xhost` 运行它们，见第 [13](13-packages.md) 篇。

## 平常怎么写代码

```text
写一点 → x fmt 目录 → x check 目录 → 照提示改 → x test 目录 → x run 目录
```

输入 `x explain X0320` 查看这个诊断的英文说明和修改示例，输入 `x explain` 列出所有编号。

`x fmt` 把代码排整齐，`x check` 找错误。每个错误都有行号和编号，多数还告诉你怎么改。照别的语言的习惯写错了（`let`、`+=`、`print`、中文标点），它会说出 X 里怎么写；加上 `--fix`，这类能直接改的它就替你改好：

```text
hello/hello.x:8:9: error X0102: changing a variable needs `set`
  hint: start the line with set, such as set count = count + 1; to declare a new variable use const or var
```
