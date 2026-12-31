# I1 测试范围：语言服务器和 VS Code 插件（Claude）

被测对象：`compiler/lsp`（命令 `x lsp`）；`compiler/sema` 新增的 `load_program_overlay`、`load_program_lenient`；`editors/vscode/syntaxes/` 的语法高亮。
依据：[`spec/lsp.md`](../../spec/lsp.md)。

都归测试员 A，写成 Rust 测试：启动 `target/debug/x lsp`，在它的标准输入输出上收发消息（`Content-Length: 字节数\r\n\r\n` 加 JSON）。每次改动后等 `publishDiagnostics` 里的 `version` 等于刚发的版本，再核对诊断，不要用固定的等待时间。位置从 0 开始，列按 UTF-16 计。

| 条目 | 内容 |
|---|---|
| **L1** 协议 | `initialize` 的能力和 spec 第 2 节的表一致；不认识的请求返回错误 -32601，不认识的通知忽略；一次收到几条消息、一条消息分几次收到都能处理；第 6 节的退出码；`shutdown` 之后的请求返回错误 |
| **L2** 诊断 | 对 `tests/tester_a/cases`、`tests/tester_b/cases` 里抽一批有错误的用例：诊断的编号、行号、数量和 `x check --json` 相同。没有保存的内容也算；改好后收到空的诊断；关掉文件后按磁盘上的内容检查。一个包里改了甲文件，乙文件的诊断跟着变；`x.pack` 写错时诊断报在 `x.pack` 上。中文、emoji 前后的列号正确 |
| **L3** 快速修复 | X0102 加 `set`，X0101 改大小写，X0170 改成最像的名字：应用以后诊断消失。没有改法的诊断不给修复 |
| **L4** 悬停、跳转、引用 | 第 2 节列出的每一种名字各一个；跨文件、跨包、标准库（跳转到的文件存在，内容是标准库的源码）；`use ... as`；`match` 的绑定、lambda 的参数、`fire` 的结果、`apply(x)`、`backward(x)`；同名的局部名字不会混在一起；内置方法有悬停、没有跳转；空白处、注释里返回 `null` |
| **L5** 补全 | 第 3 节的表，每一行一个；补全后的代码能通过语法分析；没有 `pub` 的声明、只有测试能看见的声明在别的模块里不出现；自动加的 `use` 放在正确的行；字符串和注释里为空，插值里正常 |
| **L6** 参数提示、大纲、格式化 | 第几个参数、写了名字的参数；嵌套的调用提示里面那个；大纲的层次；格式化的结果和 `x fmt` 相同，有语法错误时返回 `null` |
| **L7** 写到一半 | 第 4 节的三种情形；把 `spec/examples/` 的文件从任意位置截断、删掉任意一段以后发各种请求，进程不退出，每个请求都有回答 |
| **L8** 高亮文件 | 两个 `.tmLanguage.json` 是有效的 JSON；`grammar.md` 2.4 的每个关键字都出现在 `x.tmLanguage.json` 里 |
| **L9** 上下文词的补全 | `interface A @1 ` 后面有 `remote`、`resource`；`need b: A@1 ` 后面有 `many`；函数体的行首有 `resource`；`reweave {` 里的行首只有 `replace`、`insert`、`retire`；`replace ` 后面是可选依赖的键；`together for x in xs ` 后面有 `limit`；`String ` 后面有 `len`；膜的 `field a: U64 at 0 read ` 后面有 `layered`。写了一半的词也一样 |

VS Code 插件本身（界面）由开发者手工检查，不用写用例。

## 答疑

（开发者在这里回复对用例的异议。）
