# OS0 · 路径、环境、文件、I/O 与进程（132）

2026-12-25。Rust 1.100.1，WSL x86_64 GNU 上的同一编译器，目标为 x86_64-pc-windows-msvc 和 x86_64-unknown-linux-gnu。[机器清单](paths.json)按公开全限定路径查找。[126 的 15 页](METHODS.md)保持独立，其中两页 FileExt 继续用原记录。

| 本批项目 | 稳定且两端编译 | 仅 Windows | 仅 Linux | 实验，未编译 |
|---|---:|---:|---:|---:|
| Path、PathBuf、Component、Components | 61 | 0 | 0 | 9 |
| OsStr、OsString | 33 | 0 | 0 | 5 |
| Metadata、Permissions、DirEntry、ReadDir、FileType | 18 | 0 | 0 | 0 |
| Windows / Unix 的 ffi 和 fs 扩展 | 0 | 15 | 31 | 10 |
| env 自由函数 | 15 | 0 | 0 | 0 |
| fs 自由函数 | 21 | 0 | 0 | 1 |
| io 自由函数 | 9 | 0 | 0 | 0 |
| process 自由函数 | 3 | 0 | 0 | 1 |
| 合计 | 160 | 15 | 31 | 26 |

共 232 个条目。206 个稳定项包含 112 个自身方法、46 个扩展方法和 48 个自由函数。Windows 编译了 175 个引用，Linux 编译了 191 个。`std::fs::soft_link` 自 1.1.0 起弃用，仍在稳定集合。`std::fs::set_permissions_nofollow` 和 `std::process::abort_immediate` 为实验函数。以上只计算选定页面和目标。

## 复现

使用 [126 的准备步骤](METHODS.md) 和已校验的 `target/os0-win-std.tar.xz`，不需要安装新组件。WSL Python 3.11+，从工作树根目录运行。脚本不联网，Windows 目标库仅解到临时目录。

```bash
source ~/.cargo/env
python3 -W error -B tools/os0/paths.py target/os0-win-std.tar.xz > target/132-paths.json &&
git diff --no-index --ignore-space-at-eol tools/os0/paths.json target/132-paths.json
```

[配置](paths.toml)选择类型、扩展 trait、模块及特殊泛型实参。新增页面要检查返回类型和泛型约束。默认只为本组 AsRef 形参选择 `&str`，其他约束显式指定。模块仅扫描 rustdoc 的 Functions 表，含弃用行，不扫描示例和重导出表。与 126 共用 `methods.py` 的编译入口。没有执行清单中的操作，尤其没有改变进程环境、访问用户文件或终止进程。

## 证据与限制

- `html_sha256` 是 28 个类型或 trait 页、4 个模块页和 50 个自由函数页的原始摘要。`entries` 的 `page` 相对当前 sysroot 的 `share/doc/rust/html/std/`。`since` 和 `deprecated` 记录版本，`stability` 也受所属 trait 的实验标记约束。`unsafe` 取自该版文档声明。
- `pages.owner_generic` 记录所属类型的生命周期，`entries.generic` 记录方法或函数的形参，`reference` 为选定的具体实例。`kind` 区分自身、必需、提供和自由函数。只取直接定义，排除 Deref、自动和 blanket 实现。`ReadDir` 无直接方法，另行编译了它及 Components 的 Iterator::next、PathBuf 和 OsString 的 Deref::deref，均不计入条目。
- `checked` 记录通过 `rustc --emit=metadata` 的目标，`module_unavailable` 来自反向导入对侧模块的 E0433，`target_difference` 给出本批单端路径。`unchecked` 逐项列出缺证据的实验项。`executed` 为空。没有证明所有泛型实例、函数签名等价性、运行行为或其它目标。更换 rustdoc 版本须复核页面结构。

## 优先人工核实的行为

1. C01/C02 先对照 Unix 非 UTF-8 字节、Windows 非配对代理项、盘符相对路径和 UNC。两端的编码字节不能直接视为通用序列化格式。特别审查两个 `from_encoded_bytes_unchecked`、`env::set_var` 和 `env::remove_var` 的前置条件。
2. C06 分开核对跟随与不跟随符号链接、重解析点、目录遍历中途出错、Unix mode 和 Windows 文件属性。Windows 的卷序列号、文件索引、链接数和变更时间在本版 MetadataExt 中仍标为实验。
3. 文件和 I/O 需补截断、部分写入、权限失败、管道关闭和阻塞。进程退出类语义用隔离子进程验收。平台行为须通过实际调用确定。
