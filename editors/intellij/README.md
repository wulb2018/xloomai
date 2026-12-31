# IntelliJ 系列的插件

[English](#x-language-for-jetbrains-ides)

在 IDEA、GoLand、PyCharm、PhpStorm、RustRover 等 IDE 里编辑 X：语法高亮、诊断、快速修复、悬停、跳转、补全、格式化。

插件里没有任何语言规则：高亮用 [`editors/vscode/`](../vscode/) 里的语法文件，其余都来自语言服务器 [`x lsp`](../../spec/lsp.md)，通过 IDE 自带的官方 LSP 接口连接，不需要再装别的插件。

## 安装

1. 在 [Releases](https://github.com/wulb2018/xloomai/releases) 下载 `xlang-intellij-版本号.zip`，不用解开。工具链安装包的 `editors/` 里也有一份 `xlang-intellij.zip`，是工具链发布时的版本。
2. 设置 → 插件 → 齿轮图标 → “从磁盘安装插件…”，选这个文件，然后重启 IDE。
3. 装好 [X 工具链](https://wulb2018.github.io/xloomai/01-start.html)，让插件找到 X 的编译器 `x`，两种办法选一种：
   - 把 `x` 所在的目录加进环境变量 PATH，再重启 IDE；
   - 设置 → 语言和框架 → X，写明 `x` 的路径，马上生效。

用“打开目录”打开项目，再打开里面的 `.x` 文件。状态栏的语言服务图标里能看到 X 的服务器，也可以在那里重启它。

## 支持哪些 IDE

2024.1 及以后的付费版本。新版 IDE 会多出一些功能：

| 功能 | 从哪个版本起 |
|---|---|
| 高亮、诊断、快速修复、悬停、跳转、补全、格式化 | 2024.1 |
| 找引用 | 2024.2 |
| 高亮同名、大纲、参数提示 | 2025.3 |

这张表来自 JetBrains 的文档。不支持开源版的 IDEA、PyCharm，它们没有官方的 LSP 接口。也不支持 Android Studio：2026.2.3 里已经有这个接口，但没有插件要求的付费版模块 `com.intellij.modules.ultimate`。IDEA 2025.2 起不订阅也有这个接口，但没有在不订阅的状态下试过。

## 已知限制

- **只管项目目录里的文件。** 这是官方接口定死的。跳进标准库能看到源码和高亮，但在里面不能再悬停、跳转；单独打开一个项目外的 `.x` 文件只有高亮。
- `x.pack` 只有高亮和诊断，和服务器一致。
- 编辑器上方可能出现“Plugin supporting \*.x files found”，推荐装 Haskeletor。那是另一个项目的插件，和 X 无关，**不要装**，点“Ignore extension”忽略它。

## 构建

只要 JDK 17 或更新的版本，加上本机装好的任意一个支持的 IDE，不下载任何东西。在仓库根目录运行：

```powershell
& "JDK 的目录\bin\java.exe" "-Dfile.encoding=UTF-8" editors/intellij/Build.java "IDE 的安装目录"
```

结果是 `target/intellij/xlang-intellij.zip`。发布用的包要用最老的 IDE（2024.1）构建，这样才不会用到老版本里没有的接口。新版 IDE 的库要用它自带的 `jbr\bin\java.exe` 来构建，可以用来检查有没有接口被删掉。

RustRover 2026.3 起，这里用的 LSP 接口有了新的名字，旧的标成了“已过时”，仍然可用。等不再支持 2026.2 以前的版本时再换。

插件的版本号在 `plugin.xml` 里，和 VS Code 插件的一起改。每一版改了什么，见 [VS Code 插件的说明](../vscode/README.md#版本)。

## 文件

| 文件 | 内容 |
|---|---|
| `src/…/XServerProvider.java` | 打开 `.x`、`x.pack` 时启动 `x lsp`；找不到 `x` 时提示 |
| `src/…/XFileWatcher.java` | 磁盘上的 X 文件被别的程序改了，通知服务器重新分析 |
| `src/…/XGrammar.java` | 把 VS Code 的语法文件交给 IDE 的 TextMate 功能 |
| `src/…/XSettings.java`、`XConfigurable.java` | `x` 的路径和设置页。设置对整个 IDE 生效，项目不能指定要运行哪个程序 |
| `resources/META-INF/plugin.xml` | 插件清单 |
| `Build.java` | 构建程序 |

---

# X language for JetBrains IDEs

Syntax highlighting, diagnostics, quick fixes, hover, go to definition, completion and formatting for X in the paid JetBrains IDEs (IDEA, GoLand, PyCharm, PhpStorm, RustRover and others), 2024.1 or later. The open-source editions and Android Studio are not supported, because they lack the official LSP interface.

1. Download `xlang-intellij-<version>.zip` from [Releases](https://github.com/wulb2018/xloomai/releases). Do not unzip it.
2. Settings → Plugins → gear icon → "Install Plugin from Disk…", pick the file, then restart the IDE.
3. Install the [X toolchain](https://wulb2018.github.io/xloomai/en/01-start.html). Add its folder to PATH and restart the IDE, or set the path to `x` in Settings → Languages & Frameworks → X.

Open the project as a folder: only files inside the project get diagnostics and completion. Messages are in Chinese for now.

If the IDE says "Plugin supporting \*.x files found" and offers Haskeletor, click "Ignore extension". That plugin is unrelated to X.
