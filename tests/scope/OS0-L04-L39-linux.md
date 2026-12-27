# L04、L39 · 增量核对

1. A 按 [L03](OS0-L03-linux.md) 准备 WSL 的 1.100.1 和标准库归档，运行 `python3 -B tools/os0/extensions.py target/os0-win-std.tar.xz > target/L04.json`，比较 [扩展记录](../../tools/os0/extensions.json)。18 个目录、442 页，另保留 104 条跳转，不跟随脚本。排除 L03 已计的路径。imports 每行对应全名、页、类别、稳定版、弃用版、两目标结果。每行单独导入，记录对应行的不可用诊断，再对其余行编译至无错误。编译成功指名称可导入，不代表行为一致。
2. 新增 312 个入口，两端共有 223、仅 Windows 33、仅 GNU Linux 56。另 397 个成员仅核对文档，含 334 个自身方法、57 个 trait 方法、3 个关联常量、3 个关联类型。未覆盖全部平台条件和硬件专用接口，文档成员不能加入编译合计。环境沿用 [123](../../tools/os0/README.md) 与 [L41](OS5-L41-linux.md)，本次调度噪声见 [L39 文件基准](OS1-L01-L05-linux.md)。独立 Linux 实机与真正无桌面机器仍缺。
3. 另跑 `python3 -B tools/os0/members.py target/os0-win-std.tar.xz > target/L04m.json`，对照 [成员补验](../../tools/os0/members.json)。逐行记录原名、引用表达式、按 Windows 和 Linux 顺序排列的编译位。以父项实际可用的目标选择引用，使用具体类型或带 trait 限制的泛型函数检查，不执行函数、不解引用指针。397 项中 305 共同、17 仅 Windows、75 仅 Linux。未测每一种泛型参数和 trait 实现。

两端运行 `python -B tools/os0/audit.py`，WSL 用 python3，比较 [汇总](../../tools/os0/audit.json)。可传前一版 gaps.json 的本机路径，以全名报告新增、移除和属性变化。默认与当前清单自身比较，不能推断历史没有变更。检查原输入摘要、编译版本、去重、成对快照和读取器观测一致性。加入成员补验后三表合计 1170 共同、71 仅 Windows、179 仅 Linux。快照保存摘要和章节名，不同平台的时间和原始码不做相等断言。
4. A 用临时副本检查增删与字段变化，核对各平台环境、原生、公共包和跨进程的测量口径。仅文件读取有四路实测，缺后续能力、平台设备、原生 Linux 和长期压力，不能作为 OS9 完成结论。

## L04 独立环境补验

2026-12-26 按 [双机步骤](OS4-L18-pair-linux.md) 运行 probe.py。云主机 Ubuntu
26.04.1 LTS x86_64、内核 7.0.0、glibc 2.43、4 逻辑 CPU、Python 3.14.4。
无 WSL 和容器标记，无 DISPLAY、WAYLAND_DISPLAY，用户 D-Bus 响应。
没有 rustc、cargo 或 pkg-config。图形和音频库版本未知。编译对照沿用双目标数据。

在该机用 time.monotonic_ns 计时 python3 -B pair.py --local 子进程，串行运行，
输出重定向到 DEVNULL。预热 343186 微秒，随后十次耗时（微秒）为
316503、357454、346433、296134、320195、326923、309079、346432、298661、436839。
中位数 323559。包含启动、临时证书生成和回环，仅作本次端到端波动记录，
不能分离调度噪声或估算公网时延。L39 仍缺实机多路径对照和长跑。

## 2026-12-27　b74d57d 增量复核

用 git show ecf7e36:tools/os0/gaps.json 生成临时旧清单，作为 tools/os0/audit.py
的位置参数。Windows、WSL 均与当前 audit.json 相同，11 对证据，过期 0，
共有 1170，Windows 独有 71，Linux 独有 179，增删改均空。
tools/release/ide_inventory.py 两端整份匹配已提交清单，124 个输入，
inputs_sha256 为 19075aed562e25202d1c2b3750d67a68ff52dd72781a0c052de9a3b11f69ce36。
相对 ecf7e36，变化字段为 candidates、desktop、files、inputs_sha256。

i7-13700K，同机开发构建，CARGO_PROFILE_DEV_DEBUG=0，tools/os1/reader.py，
预热 10 次、测 100 次。每格为 p50 / p95，单位 ns。

| 环境及 rustc | Rust | x_files | 公共 X | 新进程 |
|---|---:|---:|---:|---:|
| Windows 1.95.0 | 33800 / 39100 | 84000 / 102000 | 411300 / 475500 | 17246600 / 18044000 |
| WSL 本地卷 1.100.1 | 970 / 999 | 3450 / 3559 | 338564 / 413386 | 5765266 / 6134726 |

两端 cases 各 3 项均与 reader-{windows,linux}.json 相符。usage、restart
每轮各 1000 次排空、10 次重织、500 次取消和 1 次待决撤权，逐次回基线，
最终归零。峰值字节首轮和重启分别为 Windows 27279360 / 27148288，
WSL 27516928 / 27828224。工具链、文件系统不同，有并行负载。
仅覆盖读取器路径，不能外推发行性能、全部 C01 至 C34 或 IDE 整机长跑。

80a0776 含 1ae807e 的 GTK 修复，再跑上述双端审计。换行统一为 LF 后，
audit.py 输出 SHA256 为 dd39179fd5f41e6517e6db63202db3fe97d2f68e570febc75c758f0e47d1faa9，
ide_inventory.py 为 b42712063e33d2043fcfdabcb382d1adabda3f371830aa0c66b6ead6def611fb。
两端与 b74d57d 本轮结果一致。
