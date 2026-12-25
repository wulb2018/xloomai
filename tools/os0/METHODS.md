# 126 · 15 页标准库方法复核

[结果](methods.json)以页路径和方法名为键。2026-12-25 对照 rustdoc 1.95.0（Windows）和 1.100.1（WSL）。每页保留原始字节 SHA-256。`previous_differences` 保存旧值，null 表示旧页没有。`kind` 区分自身、必需、提供，`since` 表示稳定起点，`deprecated` 表示弃用起点。只解析两个固定版本的 rustdoc，遇到版本不符、空页或重复项会中止。仅在条目头及紧邻的状态说明中查标记，排除后续 trait 实现、自动和 blanket impl。按公开路径计数，重导出只在选定页算一次。

- 1.100.1 共 101 个稳定方法（含已弃用），通用 85，Windows 扩展 5，Unix 扩展 11。两目标分别编译 90、96 个方法引用，反向导入对侧模块均报 E0433。唯一弃用的是 Unix CommandExt.before_exec，始于 1.37.0。
- 1.95.0 稳定 100 个。Windows CommandExt.show_window 旧页为实验项，`std/src/os/windows/process.rs` 标注从 1.100.0 稳定。Read.read 两版均稳定，1.100.1 从必需改为提供，`alloc/src/io/read.rs` 默认调用 read_buf。这不证明所有实现均可省略 read。
- 新版 36 项实验方法不计入，新增 Read.read_be、read_le，Windows FileExt.seek_read_exact、seek_write_all，Windows CommandExt.desktop 和 Command.get_resolved_envs。未核对实验方法可调用性、完整签名兼容、其他目标、未列接口与运行时语义。旧页只比较文档。对 Windows 目标使用同版编译器和临时标准库，未在 Windows 运行 Rust 1.100.1。

## 复现

依 [123](README.md) 备好源码、发布清单和 WSL 快照。Windows 归档对应清单 `pkg.rust-std.target.x86_64-pc-windows-msvc`，脚本检查其 SHA-256 后仅在临时目录放置 rlib/rmeta。以下用 PowerShell 7，从仓库根运行，旧工具链在 C 盘。

```powershell
$env:Path="$HOME/.cargo/bin;$env:Path"
$old=(rustc --print sysroot).Replace('\','/').Replace('C:','/mnt/c')
curl.exe -fSL https://static.rust-lang.org/dist/2026-11-27/rust-std-1.100.1-x86_64-pc-windows-msvc.tar.xz -o target/os0-win-std.tar.xz
wsl.exe bash -lc "source ~/.cargo/env; python3 tools/os0/methods.py '$old/share/doc/rust/html/std' target/os0-win-std.tar.xz target/rust-src-1.100.1.tar.xz > target/os0-methods.json"
git diff --no-index --ignore-space-at-eol tools/os0/methods.json target/os0-methods.json
```

脚本用 1.100.1 的两目标 cfg 对照 `wsl.json`，按平台模块选择扩展，用具体类型和完全限定名生成方法引用，经 `rustc --emit=metadata` 确认可见且稳定。只在全部通过后输出。增加页面时同步指定类型、泛型实参和适用平台，重新核对 rustdoc 结构。
