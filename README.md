# X · 为 AI 智能体设计的编程语言

**[English](README.en.md)** · [手册](https://wulb2018.github.io/xloomai/) · [语言规范](spec/grammar.md) · [更新日志](CHANGELOG.md) · [beta 说明和已知限制](docs/release/0.1.0-beta.1.md)

> **第一个 beta 版是 0.1.0-beta.1。** 在 [Releases](https://github.com/wulb2018/xloomai/releases) 下载，也可以[从源码编译](docs/repository.md)。beta 阶段语法和镜像格式可能会变。

AI 会写代码，也会替你操作真实的世界：发邮件、改文件、花钱、升级自己。X 把这些事变成语言的一部分：**哪一步撤不回来、要花多少钱、改之前要不要给人看，代码里都写明，由编译器检查。**

程序由一根根“线”织成。线可以在运行中织入、拆出、换掉，其他部分照常工作。X 编译成机器码，没有虚拟机。

[观看演示《一分钟，改四次》](https://www.bilibili.com/video/BV1Ka2ezGEkB)（B 站，72 秒）。计时器走了 26 秒，这时改成倒计时，会从几秒开始倒数？

## 看一眼

### 不停机换掉一部分，状态还在

```x
/// 计数器。
strand Counter @1 {
    keep value: I64 = 0

    /// 加一，返回新的值。
    tool bump() -> I64 {
        set value = value + 1
        return value
    }
}
```

第 2 版改成“每次加十”。程序运行时直接换上去：

```powershell
xhost build1/counter.Counter.xs --call-json '1.bump={}' --replace 1 build2/counter.Counter.xs --call-json '1.bump={}'
```

```text
1.bump = 1
1.bump = 11
```

`keep` 的值交给了新版本。新版本启动失败时，自动退回旧版本。

### 撤不回来的事，必须写出来

```x
/// 发邮件的地方。
interface Mail @1 {
    /// 发一封信，返回编号。
    fn send(to: String, body: String) -> Result[U64, MailErr] uses fire
    /// 再发一封更正。
    fn apologize(id: U64) uses fire
}

/// 发信失败。
pub choice MailErr {
    refused
}

/// 通知买家。
strand Notice @1 {
    need mail: Mail@1

    /// 告诉买家订单已发货。
    /// who: 收件人
    tool shipped(who: String len 1..=50) -> Result[U64, MailErr] uses fire {
        const id = fire mail.send(to: who, body: "您的订单已发货")?
            compensate mail.apologize(it)
        return ok(id)
    }
}
```

- `fire` 表示做了就收不回来，`compensate` 写明后面出错时怎么补救。漏写 `fire`，编译不通过。
- 给大模型用的工具说明不用另写，编译器从类型和注释生成 JSON Schema，`len 1..=50` 这样的限制也在里面。

## X 特别在哪里

| | |
|---|---|
| **热织入、热拆出、热替换** | 语言本身支持，不靠重启，也不靠外加的插件框架。换线时状态可以保留或迁移 |
| **可撤销的操作** | `do` 做的事，拆线时按相反的顺序自动撤回。`x test` 会检查撤得对不对 |
| **副作用看得见** | `fire` 收不回来，`pay` 要花钱。函数签名里就能看到，调用的人也必须写 |
| **预算写在代码里** | `pay model.ask(...) within 2000tok, 8s`：最多 2000 个 token、8 秒，超出就停 |
| **先看草稿，再动手** | 返回 `Preview` 的工具先给人看改完的样子，同意以后才执行 |
| **默认什么都碰不到** | 文件、网络、程序、key 都要逐项放行。应用读不到 key 的内容，由宿主发请求时填上 |
| **工具说明自动生成** | 一份代码，既是程序，也是大模型的工具 |
| **和别的语言的程序共用内存** | 对方按约定开放一块内存，X 按声明的布局直接读写 |
| **机器码，编译快** | 小程序编译只要几十毫秒，见下面的数据 |
| **AI 能学会** | 自带给大模型看的[语法手册](skills/x-lang/SKILL.md)，手册里的每段代码都由程序检查过 |

**请注意：** 已经发出去的邮件、请求和花掉的钱，X 收不回来。它做的是让这些事提前写明、有预算、有补救办法。`.xs` 镜像是机器码，和宿主在同一个进程里，只运行你信得过的。

## 性能

和 Go 1.26 比，数字是 X 的用时除以 Go 的用时，越小越好：

| 递归 | 排序 | JSON | 并行 | 整数循环 | 小数运算 | 文字做键的表 | 线间调用 |
|--:|--:|--:|--:|--:|--:|--:|--:|
| 0.9 | 0.9 | 1.0 | 1.0 | 1.9 | 1.9 | 2.4 | 2.9 |

同一批小程序，X 编译用十几到四十几毫秒，Go 约 1 秒。这是 2026-12-23 在 i7-13700K、Windows 上用提交 879bd42 测的，不是 beta 版的成绩。全部 12 项、Linux 的数字和测法见[完整报告](tools/bench/REPORT.md)。

## X IDE：说出想要的软件

Windows 上的 X IDE 带一个会写 X 的智能体。你用文字或语音说要什么，它写代码、写测试、试运行，你确认以后交付成一个能双击打开的程序。

- 大模型由你选，用你自己的 key。**对话、截图和你同意读取的文件会发给你选的那家服务。**
- 读写文件夹、运行命令、联网之前会先问你。
- 需要 64 位 Windows 和 WebView2。用法见 [IDE 说明](ide/x/README.md)。

## 五分钟开始

下载工具链，解压，把文件夹加进 PATH，然后：

```powershell
x new hello
x test hello
x run hello greet name=小明
```

接着看[手册第 1 篇](docs/manual/01-start.md)。编辑器插件支持 VS Code 和 JetBrains 系列。

**让 AI 写 X：** 把 [`skills/x-lang/`](skills/x-lang/SKILL.md) 交给你的 AI。用 Claude Code 时，把这个目录复制到 `~/.claude/skills/`。

## 名字的由来

X 是一台织机，程序是织出来的布：加载叫**织入**，卸载叫**拆出**，热替换叫**换线**。`xloomai` = x + loom（织机）+ ai。

可撤销的效应和随时装拆的设计，来自 Cordis 论文 *A Programming Paradigm for Spatiotemporal Composability*。

## 反馈

- 问题和建议：[Issues](https://github.com/wulb2018/xloomai/issues)
- 安全问题请不要公开发，见 [SECURITY.md](SECURITY.md)
- 看源码、自己编译：[仓库结构和开发](docs/repository.md)

## 许可证

Copyright 2026 The X Language Authors。X 使用 [Apache-2.0 许可证，附加运行库例外](LICENSE)：

- **你用 X 写的程序归你。** 可以闭源，可以收费，怎么授权由你决定。
- 分发你的程序时，里面带着的 X 标准库、宿主 `xhost` 和 X IDE 的组件，不要求你署名或附上 X 的许可证。
- 其中的第三方代码仍按各自的许可证。工具链压缩包的 `licenses/` 里有清单和原文，分发程序时请一起带上。
- 要改 X 本身再发布，或者把 X 当作开发工具转发，按 Apache-2.0 的要求做：带上许可证，注明改了哪些文件。

以 [LICENSE](LICENSE) 的英文原文为准。
