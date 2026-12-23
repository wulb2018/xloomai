# R3 安装包 测试范围

被测对象：`tools/release/`，`compiler/link/src/pe.rs`（自带的链接器），`x --version`、`xhost --version`。
依据：[`tools/release/README.md`](../../tools/release/README.md)，需求单 078 A。
负责人：Linux。

## 怎么测

先运行 `bash tools/release/pack.sh`，再把包解到别的目录里用。Windows 上不要把 `target/` 放进 PATH。

| 编号 | 测什么 |
|---|---|
| **RL1** 打包 | 一条命令得到两个包和校验值；只打一个；没有 2024.1 的 IDE 时没有 IntelliJ 插件，但照样出包；连打两次结果能用 |
| **RL2** 解开就能用 | PATH 里没有 Rust、没有源码目录时，`check`、`fmt`、`test`、`build`、`lsp` 和 `xhost` 都能用；目录名里有空格、汉字；放在别的盘；从别的目录运行 |
| **RL3** 三个程序不在一起 | 少了 `xtest`、`xhost` 时，用到它的命令说清楚缺什么 |
| **RL4** 包里的文档 | `README.md` 照着做能成；每个 `.md` 里的链接都打得开；两个插件能装进编辑器 |
| **RL5** 版本号 | `x --version`、`xhost --version` 和根目录 `Cargo.toml` 一致，退出码 0；后面多写参数时 `x` 给出用法 |
| **RL6** 自带的链接器和 LLD 一样 | 同一个程序，不设和设了 `X_RUST_LLD`（写 `rust-lld` 的完整路径）各编译一次，`.xs` 逐字节相同：很小的、几千个函数的、有很多文字常量的、XIR 用例 |
| **RL7** 链接出错 | `X_RUST_LLD` 指向不存在的文件时报错，旧的 `.xs` 还在，没有留下 `.x-link-` 开头的目录；输出目录不能写、`.xs` 正被宿主用着 |
| **RL8** Linux 的要求 | 在 Ubuntu 22.04、Debian 12、Rocky 9 上能运行；没有 OpenSSL 3 时的提示 |

| **RL9** 许可声明 | 两个包里都有 `licenses/`：`README.md` 里的库和版本，与 `cargo tree -p x -p xhost -p xtest -e normal --target 那个系统` 列出的一致，一个不多、一个不少；`texts.txt` 里的原文和各个库源码里的许可证文件一致，没有乱码；源码里没有许可证文件的单独列在开头；断网也能打包；里面没有打包的人的目录名 |

## 已跑过的检查

- `cargo test -p x_link`：四种节、三种重定位、跨页的重定位表、缺符号、不认识的节；把目标文件逐字节弄坏、逐字节截短，不会崩溃。
- RL6：仓库里能编译的 131 个 X 程序、24 个 XIR 单元，和 300、3000、12000 个函数的生成程序（最大 7.7 MB），全部逐字节相同。
- `verify.sh` 两个系统都通过（RL2、RL5 的一部分）。
- 加了许可声明以后重新打包（879bd42）：`verify.sh` 两个系统都通过；清单 Windows 126 个库、Linux 117 个库。RL9 里逐个核对原文没有做过。
- 用包里的程序跑两位测试员的 1078 个用例和标准库的 25 个测试，两个系统都全部通过，输出一样。
- 没有测过：RL8，只在 WSL 的 Ubuntu 上跑过；RL4 里装进编辑器（插件本身以前装过）；没有开发工具的干净电脑。

## 答疑

（开发者在这里回复对用例的异议。）
