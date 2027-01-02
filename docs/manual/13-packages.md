# 13　包和部署

程序变大以后，要分目录、用别的包，还要把编译好的程序放到别处运行。这一章讲这些。

## 目录就是模块

一个包是一个带 `x.pack` 的目录。包里每个直接放着 `.x` 文件的目录是一个**模块**：

- 同一个目录里的文件互相看得见，不用引入。
- 别的目录里的，先写 `use 包名.目录名`，再写 `目录名.名字`，而且那个声明要写 `pub`。
- 名字撞了，或者太长，用 `as` 换一个：`use tools_common.style as look`。
- 目录名只能用小写字母、数字和下划线。

不在包里的单个 `.x` 文件也能运行，但是只能用标准库，不能联网，也看不见旁边的文件。所以超过一个文件就建包，`x new` 会建好。

## 用别的包

下面有两个包。`tools_common` 放共用的函数，其中一个在子目录里：

```pack tools_common/x.pack
pack tools_common @1.2.0
/// 共用的函数。
```

```x tools_common/hello.x
/// 打招呼的话。
/// name: 对方的名字
pub fn hello(name: String) -> String {
    return "你好，\{name}"
}
```

```x tools_common/style/box.x
/// 加上方括号。
/// line: 一行文字
pub fn box(line: String) -> String {
    return "[\{line}]"
}
```

`greeter` 用它：

```pack greeter/x.pack
pack greeter @0.1.0

// 相对于这个文件所在的目录
depend tools_common @1.0 from path "../tools_common"
```

```x greeter/greeter.x
use tools_common
use tools_common.style as look

/// 问候。
strand Greeter @1 {
    keep times: I64 = 0

    /// 问好，带上这是第几次。
    /// name: 对方的名字
    tool greet(name: String len 1..=20) -> String {
        set times = times + 1
        return look.box("\{tools_common.hello(name)} \{times}")
    }
}
```

放在 git 上的包这样写，标签、分支、提交号选一个：

```text
depend web_kit @0.3 from git "https://example.com/web_kit.git" tag "v0.3.0"
depend web_kit @0.3 from git "https://example.com/web_kit.git" branch "main"
depend web_kit @0.3 from git "https://example.com/web_kit.git" rev "3f2a…"
```

- `@1.0` 是版本要求：主版本号要一样，而且不低于它。主版本号是 0 时，次版本号也要一样。
- git 上的包由 `x build` 下载，选中的提交号写进 `x.lock`。**`x.lock` 要提交到 git**，别人编译到的才是同一份。`.x/` 和 `build/` 是下载和编译出来的，不用提交。
- `x check` 不联网。它说找不到 git 上的包时，先运行一次 `x build`。
- `--locked` 不许改 `x.lock`，`--offline` 不联网，`--update` 重新选 git 包的版本。
- 两个包不能互相依赖。
- 没有公共的包仓库，只能用本地目录和 git 地址。

**依赖的包不能自己拿权限。** 它要联网、用 key，由你的包来给：

```text
allow net "api.example.com:443" for web_kit
allow key "model" for web_kit
```

`x.pack` 里能写的就是 `pack`、`depend`、`allow net`、`allow key`、`listen`、`start` 这几种行，再加 `//` 注释（要独占一行）和 `///` 说明。

## 编译好，放到别处运行

`x run` 适合自己用，每次都重新编译。要交给别人，或者放到服务器上，就先编译：

```powershell
x build greeter --out build
```

每根线得到一个 `.xs` 文件；有工具的，旁边多一份工具说明 `线全名.tools.json`。对方只要有 `xhost` 和这些文件，不用装 `x`。同一份 `.xs` 在 Windows 和 Linux 上都能用。

- `.xs` 和它的 `.tools.json` 是同一次编译出来的一对，要一起复制，也不要改 `.tools.json`。对不上时，`--call-json` 会拒绝，并请你重新运行 `x build`。
- `xhost` 要和编译用的 `x` 是同一个版本。旧的 `xhost` 会拒绝新编译的 `.xs`。

```powershell
xhost --state data build/greeter.Greeter.xs --call-json '1.greet={"name":"小明"}'
```

要一直开着，把线都列出来，最后写 `--serve`：

```powershell
xhost --state data --allow-net api.example.com:443 build/app.Api.xs build/app.Web.xs --keep-tool 1.refresh --serve
```

- 放行的选项写在 `.xs` **前面**，操作写在后面。编号是 `.xs` 的先后，从 1 开始。
- **线之间靠名字配对**：`need clock: Clock@1` 要有一根线 `give clock: Clock@1`，名字、接口、版本都一样。对不上时会说`missing dependency`。
- `--state 目录` 存 `keep` 的数据，一个目录同一时刻只能给一个 `xhost` 用。内容不加密，不要放密码。
- `--versions 文件` 记下换过的新版本、装过的插件，下次启动接着用。
- `--listen 127.0.0.1:8080=0.0.0.0:80` 换一个监听地址，不用重新编译。放到公网上时，前面要有处理 HTTPS 的服务器。
- 只装来源可信的 `.xs`。它是机器码，加载以后就在宿主的进程里运行。

启动不了时看退出码：`x run` 是 0 做成了，1 源码有错误、工具失败、没有同意、启动不了，2 命令写错了。

## 做成一个文件

在 Windows 上进入 X 源码目录，编译并运行示例。

```powershell
x build examples/pick --exe pick.exe
"one cat" | .\pick.exe cat
```

包的 `x.pack` 里要有 `start`。对方的系统和处理器架构与你相同，就能直接运行这个文件，不用安装 X。所有参数都交给程序，包括 `--help`。

在 `x build` 时只放行程序真正需要的权限，做好以后就不能改了。根包自动得到终端。程序要存数据时，加上 `--state "{data}"`，就会用当前用户数据目录下以包名命名的目录。路径开头的 `{exe}` 代表程序所在目录。其他相对路径从启动时的当前目录算。

- 密钥留在用户自己的电脑上。先在那里用 `xhost key set` 存好。没装 X 时，单独提供配套的 `xhost` 用来存密钥。
- 把 `pick-licenses.txt` 和 `pick.exe` 一起交给对方。若 `x` 旁边没有 `licenses/`，分发前用 `tools/release/licenses.sh` 准备好声明。
- 文件默认没有签名。从网上下载后首次运行，Windows 可能提醒“未知发布者”。可以用自己的证书在生成后签名，命令是 `signtool sign /fd SHA256 …`。
- 镜像不压缩，运行时也不解到临时目录，以减少误报。遇到误报时，可去杀毒软件厂商的网站提交样本，请厂商复核。

在 Linux 上做的文件只能在 Linux 上运行：

- 从网上下载以后没有执行权限，先运行 `chmod +x 文件`。
- 不要对它用 `strip`，也不要去掉读的权限。不然程序找不到自己带的内容，会变成普通的 `xhost`。
- 它所在的磁盘不能设成禁止运行程序（`noexec`）。目录只读没有关系。

## 放在两台机器上

一根线可以用另一台机器上的线，代码和用本机的完全一样。只要在接口后面写 `remote`：

```pack library/x.pack
pack library @1.0.0
```

```x library/library.x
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

/// 放在有书目的机器上。
strand Shelf @1 {
    /// 查书的服务。
    give books: Books@1
    keep titles: List[String] = ["猫的习性", "怎样养猫", "狗的习性"]

    weave {
        provide books = self
    }

    fn find(word: String) -> Result[List[String], FindErr] {
        if word.contains("*") {
            return err(FindErr.bad_query(reason: "不支持通配符"))
        }
        return ok(titles.filter(|t| t.contains(word)))
    }
}

/// 放在另一台机器上。
strand Reader @1 {
    need books: Books@1

    /// 查书。
    /// word: 书名里的一段文字
    tool search(word: String len 1..=50) -> Result[List[String], FindErr] {
        return books.find(word)
    }
}
```

```x library/library_test.x
test "查得到" {
    weave Shelf
    const r = weave Reader
    expect r.search("猫") == ok(["猫的习性", "怎样养猫"])
    expect r.search("*") == err(FindErr.bad_query(reason: "不支持通配符"))
}
```

先在一台电脑上试。开两个终端，一个提供，一个使用：

```powershell
xhost --rpc-loopback build/library.Shelf.xs --rpc-export 1.books=127.0.0.1:17950 --serve-ms 60000
```

```powershell
xhost --rpc-loopback --wait-ms 2000 build/library.Reader.xs --rpc-connect 1.books=127.0.0.1:17950 --call-json '1.search={"word":"猫"}'
```

`--rpc-loopback` 不加密，只能在本机用。真的放在两台机器上时去掉它，两边改用 TLS，用环境变量告诉 `xhost`：

| 环境变量 | 哪一边 | 内容 |
|---|---|---|
| `X_RPC_TOKEN_FILE` | 两边 | 同一个 32 字节随机令牌的文件 |
| `X_RPC_P12_FILE`、`X_RPC_P12_PASSWORD` | 提供的一边 | 带私钥的 PKCS#12 证书和它的密码 |
| `X_RPC_SERVER_NAME` | 使用的一边 | 证书里的域名 |
| `X_RPC_CA_FILE` | 使用的一边 | 用自己的 CA 时，它的根证书（DER 格式） |

写接口时要注意：

- 只能有 `fn`，不能有 `act` 和 `uses pay`。范围和长度限制只能写在参数的最外层，不能写在返回值、记录的字段、列表的元素上。
- **连接断了，等于这个依赖离开了**：正在进行的调用取消，要用它的线暂停，连上以后再继续。
- **不会自动重试。** 断开时不知道对方做没做。会产生后果的调用，参数里带一个编号，让对方认出重复的。
- 以后改接口，可以在末尾加函数，在记录末尾加 `Option` 的字段。别的改动要换版本号。
- 接口和它用到的类型放在一个包里，两边都依赖这个包。

更多规则见 [`spec/remote.md`](../../spec/remote.md)，部署见 [`runtime/remote`](../../runtime/remote/README.md)。

## 把程序给别人

用 `--exe` 做好的命令行程序，把程序文件和许可声明一起发给对方就行。对方不用安装 X。

- 你用 X 写的程序归你，可以闭源和收费，不用注明用了 X。`xhost` 和标准库跟着你的程序一起给出去时也一样。
- 随 X 一起的第三方代码有自己的许可证，放在安装包的 `licenses/` 里。把 `xhost` 交给别人时，把这个目录一起带上。

准确的说法以 [LICENSE](../../LICENSE) 为准。
