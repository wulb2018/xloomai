# X 语言的 VS Code 插件

语法高亮，以及由语言服务器 `x lsp` 提供的诊断、悬停说明、跳转、找引用、补全、参数提示、大纲、格式化和快速修复。

## 安装

1. 编译 `x`：`cargo build --release -p x`，把 `target/release` 加进 PATH；或者装好插件以后，在设置里把 `x.path` 写成 `x` 程序的完整路径。
2. 打包：`node editors/vscode/pack.js`（需要 Node.js 22.2 以上，不下载任何东西），得到 `target/x-lang-0.1.0.vsix`。
3. 安装：`code --install-extension target/x-lang-0.1.0.vsix`，然后重新加载窗口。

更新插件时重复第 2、3 步。更新 `x` 之前，先关掉 VS Code 或者停用插件：Windows 上正在运行的程序不能被覆盖。

## 设置

| 设置 | 默认 | 含义 |
|---|---|---|
| `x.path` | `x` | `x` 程序的路径 |
| `x.trace` | `false` | 把和语言服务器之间的消息写进“输出”面板的 X 一栏 |

命令“X: 重新启动语言服务器”：换了新的 `x`、或者服务器出了问题时用。

## 文件

| 文件 | 内容 |
|---|---|
| `syntaxes/x.tmLanguage.json`、`syntaxes/x-pack.tmLanguage.json` | 语法高亮（TextMate 格式）。IntelliJ 系列直接导入本目录就能用 |
| `client.js` | 语言服务器的客户端 |
| `extension.js` | 把服务器的结果接到 VS Code 上 |
| `pack.js` | 打包 |

服务器支持的功能见 [spec/lsp.md](../../spec/lsp.md)。关键字改了，要同时改 `syntaxes/x.tmLanguage.json`；`x_lsp` 的单元测试会检查有没有漏掉。
