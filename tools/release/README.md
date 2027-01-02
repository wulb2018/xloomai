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
- Linux 版默认在 WSL 里用 Docker 或 Podman 编译。发行版不叫 `Ubuntu` 时用 `X_WSL` 指定。优先用 Docker，也可以设 `X_CONTAINER=podman`。首次构建镜像和下载 Cargo 依赖需要联网，正式编译时容器断网。
  也可以在另一台有容器引擎的 Linux 电脑上，从同一提交的仓库根目录运行以下命令，得到 `linux-bin.tar`。

  ```bash
  commit=$(git rev-parse HEAD)
  git archive "$commit" > source.tar
  bash tools/release/linux.sh source.tar "$commit" .
  ```

  在 Windows Git Bash 中给打包和验收指定同一份中间包，无需 WSL。只用自己可信且已按手册验证过的编译结果。脚本在编译插件和 Windows 程序前检查提交号、文件、架构和库要求。

  ```bash
  export X_LINUX_BIN='/d/构建/linux-bin.tar'
  bash tools/release/pack.sh --commit HEAD
  bash tools/release/verify.sh all batch  # 用实际批次名替换 batch
  ```

  此时 `verify.sh` 从 `release.json` 读取提交号，调用 `python -X utf8 tools/release/linux_package.py same <linux-bin.tar> <提交号> <安装包.tar.gz>`。先检查中间包，再逐字节对比三个 Linux 程序和三份许可，核对文件类型、重复项和程序的执行权限。Windows 上不再运行 Linux 程序。未设 `X_LINUX_BIN` 时仍用 WSL，两者都没有就报错。
- IntelliJ 插件要用一个 2024.1 的 JetBrains IDE 里的库来编译（为了支持这个版本）。脚本到 `C:`、`D:` 的 `Program Files\JetBrains` 里找，装在别处时用 `X_IDE` 指定。找不到时照样出包，只是里面没有这个插件。

各端源码用 git archive 从同一提交导出。每端单独使用新的编译目录，Cargo 离线并锁定依赖。编辑器插件使用自己的版本号。

## 包里有什么

在源码根目录运行 `bash tools/release/prepare.sh <新目录> [IntelliJ插件.zip]`，准备两端通用的文件并生成 VS Code 插件。打包脚本在插件就位后调用 `docs.js` 生成对应平台的说明。

`x`、`xhost`、`xtest`，`docs/manual/`、`skills/x-lang/`、`spec/`，两个编辑器插件，第三方代码的许可声明 `licenses/`，一页 `README.md`。`README.md` 由 `docs.js` 写；文档里指向包外的链接改成普通文字。

`licenses/` 由 `licenses.sh` 写：cargo 照 `Cargo.lock` 算出编进程序的依赖，从本地源码和 [notices/](notices/README.md) 离线读取许可原文。`README.md` 是清单，`texts.txt` 是原文，`rust-std.html` 是 Rust 标准库的声明。补充原文只匹配指定版本，校验 SHA-256。Windows IDE 还会核对静态加载库并单列 Microsoft WebView2 SDK。缺少第三方依赖原文或摘要不符时终止整批打包。每个包都在根目录原样保留 X 的 LICENSE（Apache-2.0 附加运行库例外，SPDX 为 `Apache-2.0 WITH Swift-exception`）。IDE 的依赖合并根 Cargo.lock 和 ide/desktop/Cargo.lock 对应的依赖树。

没有放 `membrane/`（控制别的程序用的开发包）：它要用的动态库得另外编译，现在的说明也是照源码目录写的。

## 几个决定

- **`x build` 不需要外面的链接器。** 以前要用 Rust 自带的 `rust-lld`（Windows 上 113 MB），现在自己写镜像，见 `compiler/link/src/pe.rs`。
- **Windows 版把 C 运行库编进程序里。** 新装的 Windows 上没有 `VCRUNTIME140.dll`，不编进去就打不开。
- **Linux 版在 glibc 2.28 下编译。** 这是 `renameat2` 需要的版本，也能覆盖 RHEL 8。保留动态链接，以便运行时加载原生库和录音库。逐个检查程序引用的 glibc 版本和动态库，超过 2.28 或依赖清单以外的库就停止。
- **OpenSSL 3.5.10 静态编进 Linux 程序。** 这样没有系统 `libssl.so.3` 也能启动，根证书仍用系统的。系统更新 OpenSSL 时程序不会跟着更新。遇到影响本程序的高危问题，要更新 `linux-sdk/Containerfile` 里的版本、下载地址和 SHA-256，同步更新 `licenses.sh` 的许可条目，再重新编译、验证和出包。
- **程序里没有这台电脑上的目录名。** Rust 默认会把源码的完整路径写进程序，里面有用户名。

## 验证做了什么

GitHub 的 Linux package 工作流使用同一套脚本和真实版本号，省去 IntelliJ 插件。先用 `smoke-linux.sh` 在 AlmaLinux 8、Debian 12 slim、Ubuntu 22.04 和 Fedora 上试用，再在 Linux 上用 `bash tools/release/verify.sh package <安装包.tar.gz>` 单独验证手册、许可和程序。单包模式不检查批次清单、文档源码或 SHA256SUMS。所有检查通过后只上传 `linux-bin.tar`。

完整批次用 `verify.sh all` 验证。对需要实际运行的工具链，脚本把包解到一个新的临时目录（名字里有空格和汉字），清空环境变量，PATH 里只留这个包和系统自带的程序，然后：

1. 照**包里的**手册第 1 篇，运行 `x new`、`x test`、`x run` 等每一条命令（Windows 上用自带的 PowerShell 5.1），再运行 `--version`、`x fmt --check`、`x check`；`x run` 等人打字时，把手册里 `> ` 后面的字给它；
2. 手册里写的每一行输出都要出现；
3. `x new` 建出的三个文件要和手册里印的一样；
4. 检查程序不需要 C 运行库（Windows），里面没有这台电脑的目录名，第三方代码的许可声明都在。
5. 复算三包和清单，按提交复核两个锁文件和许可证，检查平台、七个程序及 IDE 内工具链与独立包一致。在隔离目录设置 X_BUNDLE_BOOT_CHECK=1，要求隐藏启动返回 72。
6. 在运行包内程序前，用 git archive 导出清单指定提交的中英文手册、规范和技能文档。核对两个工具链包及 IDE 的 guide，缺少文档、行数变化、围栏代码或行内代码不同都会中止验收。
7. 检查 x test --json 的总数大于零，全部通过且零跳过。暂时移走解压副本中的 xtest 后要求退出码 1。

这些检查仍不能替代在从未安装过开发工具的 Windows 电脑上试用。
