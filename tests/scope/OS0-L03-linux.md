# L03 · 首六类公开入口差集

[逐行清单](../../tools/os0/gaps.json) 对应 [生成器](../../tools/os0/gaps.py)。以 name 为唯一键，columns 定义每列。Windows 为 both 加 windows，GNU Linux 为 both 加 linux。unverified 本轮均为实验项。稳定含已弃用，保留首次稳定和弃用版本。标签按模块粗分，C 字符串归 C02，C 标量与变参归 C29，环境单列。一个入口仅计一次。

| 能力 | 两端编译 | 仅 Windows | 仅 Linux | 实验未验 | 本批新增双端 |
|---|---:|---:|---:|---:|---:|
| C02 路径与字符串 | 165 | 2 | 4 | 20 | 71 |
| C03 I/O | 174 | 0 | 0 | 23 | 84 |
| C05 文件 | 82 | 15 | 31 | 21 | 18 |
| C08 进程 | 46 | 4 | 13 | 21 | 15 |
| C13 网络 | 144 | 0 | 0 | 33 | 13 |
| C29 C 类型 | 16 | 0 | 0 | 4 | 16 |
| extra 环境 | 15 | 0 | 0 | 0 | 0 |

测试员 A 独立复核以下各项。

1. 沿用 [126](../../tools/os0/METHODS.md) 的 WSL Rust 1.100.1、已校验的 Windows 标准库归档和缓存。在工作树根运行 `python3 -B tools/os0/gaps.py target/os0-win-std.tar.xz > target/L03.json && git diff --no-index --ignore-space-at-eol tools/os0/gaps.json target/L03.json`。检查编译器提交、两目标 cfg、200 页 rustdoc 原字节摘要与 Windows 标准库摘要。inputs 和 behavior_files 对仓库文件仅统一 CRLF 为 LF 后算 SHA-256。
2. 126、132、150、156 的编译证据按原记录合并。新增条目按六个模块的直接类型、常量、函数及公开成员提取，包含固定枚举变体、关联常量和缓冲方法。按具体类型引用或导入名称，仅生成元数据。确认 14 个 std::ffi 的 c_ 名字与 core::ffi、std::os::raw 同名类型指针可互用，aliases 列出两个来源，不重复计数。这里验证类型相容，不推断源码内每一次转发。
3. 逐行比较 833 个唯一键，稳定 711，共同 642、仅 Windows 21、仅 Linux 48，新增 217 个稳定入口。执行证据独立查 126 头文件布局、135 词法、141 文件、147 进程、150 错误和 156 回环。摘要不代表执行了某一行。尚未穷举 trait 实现、所有平台扩展、别名链及其它模块，留 L04。未验证 Windows 原生 1.100.1、独立 Linux、全部行为或 X 实现比例。
