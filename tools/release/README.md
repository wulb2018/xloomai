# 在本机打包

在 Windows Git Bash 的仓库根目录运行。先确保目标提交含非空的根 LICENSE 和本版打包脚本。

```bash
bash tools/release/pack.sh --commit HEAD
# 把下面的 batch 换成上一步最后打印的批次名
bash tools/release/verify.sh all batch
```

省略 `--commit` 默认取 HEAD。每批使用新的 `tools/release/out/<批次>/`，只在三个包及清单全部生成后放入。失败时不更新旧批次。指定本地批次名仍可用 `pack.sh all 名字`。不会上传、打标签或发布。

- `x-<版本>-windows-x64.zip` 和 `x-<版本>-linux-x64.tar.gz` 是工具链。
- `x-ide-<版本>-windows-x64.zip` 是含同批工具链的 Windows IDE，需要 WebView2。打包时先为 MSVC 目标静态编译四个辅助程序，再按 pack.cmd 约定复制到扁平目录，调用原脚本并逐个比对产物。
- `release.json` 记录版本、提交、工具链、目标、两份锁文件摘要、插件、包大小、程序摘要和文件清单。两次构建可对照每个包的 files 和 programs。压缩时间戳可能变化。
- `SHA256SUMS` 覆盖上述四个文件。校验值不能替代可信的来源。只对自己构建的批次运行验证脚本，它会执行包中程序和手册命令。

## 打包要什么

- Windows：Rust（MSVC）、Git Bash、Node.js 22.2 以上、Python 3.11 以上、WebView2。
- Linux 版在 WSL 里编译，要装好 Python 3、Rust、`pkg-config`、`libssl-dev`，和跑 Linux 测试一样。发行版不叫 `Ubuntu` 时用 `X_WSL` 指定。
- IntelliJ 插件要用一个 2024.1 的 JetBrains IDE 里的库来编译（为了支持这个版本）。脚本到 `C:`、`D:` 的 `Program Files\JetBrains` 里找，装在别处时用 `X_IDE` 指定。找不到时照样出包，只是里面没有这个插件。

所有构建输入取自同一次 git archive。每端单独使用新的编译目录，Cargo 离线并锁定依赖。编辑器插件使用自己的版本号。

## 包里有什么

`x`、`xhost`、`xtest`，`docs/manual/`、`skills/x-lang/`、`spec/`，两个编辑器插件，第三方代码的许可声明 `licenses/`，一页 `README.md`。`README.md` 由 `docs.js` 写；文档里指向包外的链接改成普通文字。

`licenses/` 由 `licenses.sh` 写：cargo 照 `Cargo.lock` 算出编进程序的依赖，从本地源码和 [notices/](notices/README.md) 离线读取许可原文。`README.md` 是清单，`texts.txt` 是原文，`rust-std.html` 是 Rust 标准库的声明。补充原文只匹配指定版本，校验 SHA-256。Windows IDE 还会核对静态加载库并单列 Microsoft WebView2 SDK。缺少第三方依赖原文或摘要不符时终止整批打包。每个包都在根目录原样保留 X 的 LICENSE（Apache-2.0 附加运行库例外，SPDX 为 `Apache-2.0 WITH Swift-exception`）。IDE 的依赖合并根 Cargo.lock 和 ide/desktop/Cargo.lock 对应的依赖树。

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
5. 复算三包和清单，按提交复核两个锁文件和许可证，检查平台、七个程序及 IDE 内工具链与独立包一致。在隔离目录设置 X_BUNDLE_BOOT_CHECK=1，要求隐藏启动返回 72。
6. 在运行包内程序前，用 git archive 导出清单指定提交的中英文手册、规范和技能文档。核对两个工具链包及 IDE 的 guide，缺少文档、行数变化、围栏代码或行内代码不同都会中止验收。
7. 检查 x test --json 的总数大于零，全部通过且零跳过。暂时移走解压副本中的 xtest 后要求退出码 1。

它验证不了的：在真的没装过任何开发工具的电脑上、在旧的 Linux 发行版上运行。
