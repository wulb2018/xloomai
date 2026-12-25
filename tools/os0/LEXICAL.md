# OS0 · 路径与系统字符串的本机行为（135）

2026-12-25，C01/C02。每端对同一份 [探测源码](lexical.rs) 运行两次，输出逐字节一致。每份有 23 个路径、4 个系统字符串、8 个路径列表。只处理合成内存值，不解析真实目录，不打开样本、连接共享或读取、设置环境变量。`std::env` 只用 `join_paths` 和 `split_paths`。编译与输出文件均在工作树内。

| 运行快照 | 本机编译器 | 证据 |
|---|---|---|
| [Windows](lexical-windows.json) | 1.95.0，x86_64-pc-windows-msvc | 本机 Windows 运行 |
| [Linux](lexical-linux.json) | 1.100.1，x86_64-unknown-linux-gnu | WSL Ubuntu 运行 |

[132](PATHS.md) 对两目标使用同一版 1.100.1，仅验证引用可编译。本批同时存在平台与版本差异，不能把每处差别都归因于平台，也不能据此声称 Windows 1.100.1 已执行。

## 离线复现

从工作树根目录使用现有 Python 3、Rust 与本机链接器。先有 `target/` 再重定向。传入已安装的 rustc 可执行文件，不依赖 Cargo 或第三方包。[驱动](lexical.py) 记录 rustc 发布版、提交和主机目标，临时程序退出后清理。Windows 使用 PowerShell 7。

```powershell
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B tools/os0/lexical.py $rustc > target/135-win.json
if ($LASTEXITCODE) { throw 'probe' }
git diff --no-index --ignore-space-at-eol tools/os0/lexical-windows.json target/135-win.json
```

```bash
source ~/.cargo/env
python3 -B tools/os0/lexical.py "$(rustup which rustc)" > target/135-linux.json &&
git diff --no-index --ignore-space-at-eol tools/os0/lexical-linux.json target/135-linux.json
```

## 可供两端共用的合同

- 保留原输入，另给分量视图。`a//b///c` 的普通分量是 a、b、c，`./a/./b` 保留开头的点，`a/../b` 保留双点。`a/b/` 末尾斜杠仍在原值中，文件名为 b。分量不能替代原值做无损序列化。
- 区分没有结果、结果为空和成功去前缀。空路径无父路径，`.` 的父路径为空。`alpha/item` 去不掉 `al`，`a//b///c` 去掉 `a/b` 得到 `c`。`stripped` 为 null 表示失败，空串表示成功且无剩余。去前缀不能证明路径没有逃逸，`a/../b` 去掉 `a` 后仍有 `../b`。
- `.profile` 无扩展名，`archive.tar.gz` 的主名为 `archive.tar`、扩展名为 `gz`，`file.` 的扩展名是空串。`dir/CON` 和 `dir/NUL.txt` 都能分出文件名。词法结果不承诺保留名、设备名、尾点或长路径可打开。
- 严格文本转换允许失败。有损文本只供展示。Windows 的 `[65,55296,66]` 和 `[65,55297,66]` 各含一个未配对代理项，Unix 的 `[65,128,66]` 和 `[65,129,66]` 各含一个非法 UTF-8 字节。四者均显示 `A�B`，原值不同。原始单元、文件名和单项列表拆分都无损返回。
- `[65,0,66]` 在两端都能表示，严格文本转换也成功。传入零结尾的 C 字节串或宽字符串前必须检查内嵌零，拒绝或使用明确允许内嵌零的带长度接口，不能截断。这里未向系统传值。
- `[]` 和 `[""]` 都拼成空串，拆分均得到 `[""]`。两端都保留首尾和连续的空项。若要区分零项和一个空项，需在列表层保存数量。

## 需要按平台定义的行为

`base_join_input` 的基准为 Windows `C:\base` 和 Linux `/base`。`input_join_tail` 为输入追加 `tail`。`components` 每项依次给出种类和分量的系统字符串文本，原有分隔符拼写以 `input` 为准。

| 样本 | Windows | Linux |
|---|---|---|
| `/` | 有根但不绝对，拼接保留盘符 | 有根且绝对 |
| `C:dir\item` | 有盘符、无根、相对，拼接替换基准 | 单一普通分量，追加到基准 |
| `C:\dir\item` | 有根且绝对，替换基准 | 单一普通分量 |
| `\dir\item` | 有根但不绝对，保留基准盘符 | 单一普通分量 |
| `a\b` | 两个分量 | 一个分量 |
| `unc`、`verbatim`、`verbatim_unc` | 分别识别 UNC、VerbatimDisk 和 VerbatimUNC 前缀，均为绝对路径 | 各为一个普通分量 |
| `join_paths` | 分号分隔，带分号的项加双引号，含双引号则拒绝。冒号可用 | 冒号分隔，带冒号的项拒绝，分号和双引号按原值保留 |

跨端传输系统字符串时需同时保留平台与单元种类。Windows 使用 `from_wide`、`encode_wide`，Unix 使用 `from_vec`、`as_bytes`。未使用内部编码或不安全转换。路径解析、拼接和去前缀均不代替链接解析、权限检查或文件标识。真实可打开性、路径长度限制、保留设备行为、链接与重解析点留给单独授权的文件系统验收。
