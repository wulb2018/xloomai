# I3 从接口找到实现的测试范围

改了两处：语言服务器 `x lsp`（`compiler/lsp/`，规范是 [lsp.md](../../spec/lsp.md) 第 2、4 节）多了一个请求 `textDocument/implementation`，没打开的坏文件里别的声明也查得到；给智能体用的 `x_code` 多了一个方法 `implementations`（[lib.rs](../../runtime/code/src/lib.rs)）。

Windows 和 Linux 都要测。测语言服务器时直接发 LSP 消息，写法可以照 `tests/tester_a/tests/i1_lsp_a.rs`。

| 编号 | 范围和判定 |
|---|---|
| IM1 | 光标在接口上：声明、`need` 和 `give` 后面写的接口、`need` 和 `give` 的键、代码里用到的键，都给出提供这个接口的每根线，位置是线的名字。一根线用两个键提供同一个接口时只列一次 |
| IM2 | 光标在接口的成员上：声明的地方、`键.成员(...)` 调用的地方。`fn` 找同名的 `fn` 或 `tool`，`act` 找同名的 `act`。线里没有写的不列 |
| IM3 | 两个模块各有一个同名的接口，互不混淆。接口在依赖的包或标准库里（例如 `net.Http`），提供它的线在自己的包里，也找得到 |
| IM4 | 不是接口的名字（记录、线自己的函数、膜、局部名字）返回 `null`；没有线提供的接口返回空的列表 |
| IM5 | 没有打开的文件少了括号、引号：从别的文件跳到它里面没写坏的声明，位置要对；找引用、找实现也算上它。写坏的那个声明查不到。文件改好以后（`didChangeWatchedFiles`）恢复正常 |
| IM6 | 诊断不受影响：坏文件的诊断和 `x check` 仍然完全一样 |
| IM7 | `x_code` 的 `implementations`：格式和 `references` 一样；没有线提供、不是接口时，说明写得清楚 |

## 开发者已经跑过的检查

- `cargo test -p x_lsp`：IM1、IM2、IM3（依赖的包除外）、IM4（记录和线的字段）、IM5（改好以后恢复除外）、IM6 都有自测。
- `cargo test -p x_code`：IM7。
- 随意弄坏代码再请求的测试，加上新的请求，每个示例文件 60 次，没有崩溃。
- 没有测：接口在依赖的包里；VS Code、Cursor、JetBrains 里点出来的样子。

## 答疑

（开发者在这里回复对用例的异议。）
