# L43 · 双目标结构布局复核

2026-12-25，基线 c112d39。工具 [layout.py](../../tools/abi/layout.py)，原始 [126](../../tools/abi/reference.h) 和 [180](../../tools/abi/embedded/ledger.h)，声明按 [格式 1](../../spec/c-abi.md)。独立验收归 A。

在自己的工作树构建 `cargo build -p x`。Windows 在 VS 2022 x64 Developer PowerShell 运行 `python -I -B tools/abi/layout.py target/debug/x.exe`。Linux 在本地构建目录运行 `python3 -I -B tools/abi/layout.py target/debug/x`。若按 Linux runner 从 Windows 盘进入 WSL，最后一个参数换成 `~/.cache/xloom-工作树名/target/debug/x`。需要 Python 3.10+。任一失败返回非零，两份输出可按 JSON 比较 layouts。

1. 各端对两个目标分别生成布局和 X 模块，核对 126 实测偏移、大小、对齐，以及 180 五个计数器。126 Linux 快照的旧标识 `x86_64-linux` 单独验证，生成物要求完整 GNU 三元组。确认 X 模块均可独立检查。
2. C11 严格编译只用本端目标，直接包含原头文件和生成的 c-check。在前两个记录后追加 ledger_counts 及 sample_block，后者按序含 uint16_t[3]、abi_inner[2]、ledger_counts[1]。核对长度 1 仍是数组，嵌套记录的尾填充计入步长。
3. 每种负对照均须命中具体诊断。等宽改符号命中 abi_record.id type，缩窄命中 ledger_counts.live size，数组改长度及改符号分别命中 sample_block.codes size 与 type。单字节压缩对齐命中 ledger_counts alignment，反目标命中 Expected 加目标名。工具缺失、超时和其它编译失败不能代替这些诊断。

| 本地编译 | abi_inner / abi_record 大小 | ledger_counts 大小、对齐、偏移 | sample_block 大小、对齐、偏移 | 结果 |
| --- | --- | --- | --- | --- |
| Windows MSVC x64 | 12 / 32 | 40、8、0/8/16/24/32 | 72、8、0/8/32 | 正向通过，拒绝 6/6 |
| WSL GCC x86_64 | 24 / 48 | 40、8、0/8/16/24/32 | 96、8、0/8/56 | 正向通过，拒绝 6/6 |

两端生成的 layouts 完全相同。只验证所列字段、数组和 C 布局，不验证函数调用约定、手写适配器、额外字段发现或独立 Linux。
