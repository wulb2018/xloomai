# 安装包

把 X 打成压缩包：解开，加进 PATH，不装 Rust 也能用。

```bash
bash tools/release/pack.sh        # 打包，两个系统的都打，约 2 分钟
bash tools/release/verify.sh      # 验证，约 15 秒
```

两条都在 Windows 的 Git Bash 里、仓库的任何目录下运行。后面写 `windows` 或 `linux` 只做一个。结果在 `tools/release/out/`，不入库：

| 文件 | 大小 |
|---|---|
| `x-<版本>-windows-x64.zip` | 约 7 MB |
| `x-<版本>-linux-x64.tar.gz` | 约 7 MB |
| `SHA256SUMS` | 两个包的校验值 |

脚本只在本机做包，不上传。编译时不联网，用的是已经下载过的依赖。

## 打包要什么

- Windows：Rust（MSVC）、Git Bash、Node.js 22.2 以上。
- Linux 版在 WSL 里编译，要装好 Rust、`pkg-config`、`libssl-dev`，和跑 Linux 测试一样。发行版不叫 `Ubuntu` 时用 `X_WSL` 指定。
- IntelliJ 插件要用一个 2024.1 的 JetBrains IDE 里的库来编译（为了支持这个版本）。脚本到 `C:`、`D:` 的 `Program Files\JetBrains` 里找，装在别处时用 `X_IDE` 指定。找不到时照样出包，只是里面没有这个插件。

文档和 Linux 版的程序用**提交过的**内容，Windows 版的程序用现在的源码。有没提交的改动时脚本会提醒。

## 包里有什么

`x`、`xhost`、`xtest`，`docs/manual/`、`skills/x-lang/`、`spec/`，两个编辑器插件，第三方代码的许可声明 `licenses/`，一页 `README.md`。`README.md` 由 `docs.js` 写；文档里指向包外的链接改成普通文字。

`licenses/` 由 `licenses.sh` 写：cargo 照 `Cargo.lock` 算出编进程序的依赖，许可证的原文从已经下载的源码里取，不联网。`README.md` 是清单，`texts.txt` 是原文，`rust-std.html` 是 Rust 标准库的声明。源码里没有许可证文件的依赖，在清单开头单独列出。**X 自己的许可证还没有定**，包里没有写。

没有放 `membrane/`（控制别的程序用的开发包）：它要用的动态库得另外编译，现在的说明也是照源码目录写的。

## 几个决定

- **`x build` 不需要外面的链接器。** 以前要用 Rust 自带的 `rust-lld`（Windows 上 113 MB），现在自己写镜像，见 `compiler/link/src/pe.rs`。
- **Windows 版把 C 运行库编进程序里。** 新装的 Windows 上没有 `VCRUNTIME140.dll`，不编进去就打不开。
- **Linux 版要 glibc 2.34、OpenSSL 3。** OpenSSL 用系统的，这样系统更新时一起得到安全修复。glibc 的版本打包时会自动核对，和包里 `README.md` 写的不一致就报错。
- **程序里没有这台电脑上的目录名。** Rust 默认会把源码的完整路径写进程序，里面有用户名。

## 验证做了什么

`verify.sh` 把包解到一个新的临时目录（名字里有空格和汉字），清空环境变量，PATH 里只留这个包和系统自带的程序，然后：

1. 照**包里的**手册第 1 篇，运行 `x new`、`x test`、`x run` 等每一条命令（Windows 上用自带的 PowerShell 5.1），再运行 `--version`、`x fmt --check`、`x check`；`x run` 等人打字时，把手册里 `> ` 后面的字给它；
2. 手册里写的每一行输出都要出现；
3. `x new` 建出的三个文件要和手册里印的一样；
4. 检查程序不需要 C 运行库（Windows），里面没有这台电脑的目录名，第三方代码的许可声明都在。

它验证不了的：在真的没装过任何开发工具的电脑上、在旧的 Linux 发行版上运行。
