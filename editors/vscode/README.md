# X 语言的 VS Code 插件

[English](#x-language-for-vs-code)

语法高亮，以及由语言服务器 `x lsp` 提供的诊断、悬停说明、跳转、找引用、补全、参数提示、大纲、格式化和快速修复。Cursor 也能用。

## 安装

1. 装好 [X 工具链](https://wulb2018.github.io/xloomai/01-start.html)，把 `x` 所在的文件夹加进 PATH。不想加 PATH，就在装好插件以后，在设置里把 `x.path` 写成 `x` 程序的完整路径。没有 `x` 时只有语法高亮。
2. 在 [Releases](https://github.com/wulb2018/xloomai/releases) 下载 `x-lang-版本号.vsix`。工具链安装包的 `editors/` 里也有一份 `x-lang.vsix`，是工具链发布时的版本。
3. 在 VS Code 的扩展面板里，点右上角的“…”→“从 VSIX 安装…”，选这个文件。也可以在终端里运行 `code --install-extension 文件名`，Cursor 用 `cursor --install-extension 文件名`。

更新插件时重复第 2、3 步。更新 `x` 之前，先关掉 VS Code 或者停用插件：Windows 上正在运行的程序不能被覆盖。

补全、诊断这些功能来自 `x`，不在插件里：`x` 更新了，它们才会跟着更新。

## 设置

| 设置 | 默认 | 含义 |
|---|---|---|
| `x.path` | `x` | `x` 程序的路径 |
| `x.trace` | `false` | 把和语言服务器之间的消息写进“输出”面板的 X 一栏 |

命令“X: 重新启动语言服务器”：换了新的 `x`、或者服务器出了问题时用。

## 版本

- **0.1.1**：高亮跟上现在的语法：`resource`、`remote` 接口，`many`，`len` 限制，膜字段的 `layered`，`together for` 的 `limit`，`reweave` 里的 `replace self`；方法调用按函数着色；插值里能认出字符。
- **0.1.0**：第一版。

## 改插件

在仓库根目录运行 `node editors/vscode/pack.js`（需要 Node.js 22.2 以上，不下载任何东西），得到 `target/x-lang-版本号.vsix`。

| 文件 | 内容 |
|---|---|
| `syntaxes/x.tmLanguage.json`、`syntaxes/x-pack.tmLanguage.json` | 语法高亮（TextMate 格式）。IntelliJ 系列的插件和手册网站也用它们 |
| `client.js` | 语言服务器的客户端 |
| `extension.js` | 把服务器的结果接到 VS Code 上 |
| `pack.js` | 打包 |

服务器支持的功能见 [spec/lsp.md](https://github.com/wulb2018/xloomai/blob/master/spec/lsp.md)。关键字改了，要同时改 `syntaxes/x.tmLanguage.json`；`x_lsp` 的单元测试会检查有没有漏掉。上下文词（grammar.md 2.4）测试查不到，要自己核对。

---

# X language for VS Code

Syntax highlighting, plus diagnostics, hover, go to definition, find references, completion, signature help, outline, formatting and quick fixes from the language server `x lsp`. Works in Cursor too.

## Install

1. Install the [X toolchain](https://wulb2018.github.io/xloomai/en/01-start.html) and add its folder to PATH, or set `x.path` to the full path of the `x` program. Without `x` you only get highlighting.
2. Download `x-lang-<version>.vsix` from [Releases](https://github.com/wulb2018/xloomai/releases).
3. In the Extensions view, choose "…" → "Install from VSIX…" and pick the file, or run `code --install-extension <file>` (`cursor --install-extension <file>` for Cursor).

Completion and diagnostics come from `x`, so they are updated when you update `x`. Since the version after 0.1.0-beta.1, messages are in English.
