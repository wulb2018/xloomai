# 单文件 X 应用

Windows x64 和 Linux x86_64 glibc 的控制台程序共用 [X 交付计划](plan/app.x) 和 [示例](example/count.x)。[Windows 桌面版](../../x/README.md) 的交付也使用 [std.release](../../../std/x/release.x) 和同一份[清单读取器](src/lib.rs)，保留内置编辑与 F2。控制台成品只含本机引导、一个 X 镜像和对应工具说明。

## 在当前平台构建

从仓库根目录运行。先准备本机离线编译器和模板。以下示例把模板和交付计划放在同一受信工具目录。使用私有构建目录，只处理来自可信构建方的输入。目标文件须不存在。

```
cargo build --locked --offline -p x
cargo build --locked --offline --manifest-path ide/desktop/bundle/Cargo.toml --target-dir target
target/debug/x build ide/desktop/bundle/plan --locked --offline --out target/debug
target/debug/x build ide/desktop/bundle/example --locked --offline --out target/lengths
```

Windows 在 PowerShell 运行下面的程序。也可以直接传程序路径和参数启动，工具不会调用命令解释器。

```
target/debug/x-launch.exe build target/lengths/lengths.Count.xs target/字数.exe
target/字数.exe "编织未来" "hello world"
```

Linux 在本机文件系统上生成带用户执行权限的 ELF。

```
target/debug/x-launch build target/lengths/lengths.Count.xs target/字数
target/字数 "编织未来" "hello world"
```

第一段文字有 4 个 Unicode 码点、12 个 UTF-8 字节。参数保留顺序与边界。空列表和一个空参数的结果分别有零项和一项。可以只复制成品到另一目录运行。需要相应平台的系统动态库和可写的私有临时目录。构建 Linux 模板无需 Windows 桌面工程或 WebView2。

## 构建与启动的分工

- X 计划检查入口、工具声明、目标模板、成员顺序和工具说明摘要。入口为单个无效应工具 `main(args: List[String]) -> String`。原生层读取同一份镜像和说明，检查镜像格式，按清单写入同目录临时文件，回读核对分块，最后按不覆盖方式发布。镜像最大 128 MiB，说明最大 1 MiB。构建过程只运行随工具安装的计划，不会激活应用。若目标被占用，旧文件保留。强行终止时可能留下临时文件。
- 启动时校验模板，不额外复制控制台模板，只把两个数据成员解到新临时目录。运行时激活 X 线，按镜像真实元数据再核对工具说明，调用一次入口，在标准输出写一行结果，正常退出或返回错误均释放目录。启动与工具的等待上限各为 30 秒。参数须能表示为 Unicode。运行时不自动放行文件、网络、凭据和程序。控制台应用即使收到 `build` 参数也只会把它当普通输入。
- 清单摘要用于发现损坏。来源、签名和安装根信任按[发行核验](../../../runtime/core/RELEASE.md)另行处理。运行可信成品时应一并核对整个成品与目标系统依赖。工具说明与镜像不符可能到激活后才会报错。签名安装、双槽切换和回退见 [x-install 操作手册](INSTALL.md)。桌面 IDE 仍限 Windows，控制台示例不包含图形界面。
