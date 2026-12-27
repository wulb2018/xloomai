# L37、L38 工具链前置条件

2026-12-26，基线 0f82b27。在 PATH 含本机 rustc 的终端执行
`python -B tools/os8/targets.py`（WSL 用 python3）。只查本机工具和文件，不安装目标、
不获取签名凭据、不修改启动策略、不加载驱动。

- Windows x64 rustc 1.95.0、WSL x86_64 rustc 1.100.1 均列出
  x86_64-unknown-none、aarch64-unknown-none、thumbv7em-none-eabi、
  riscv64imac-unknown-none-elf，本机 sysroot 未见对应 libcore。
  当前 PATH 可找到 objdump 和 readelf，未找到四种 QEMU 系统模拟器、GDB、LLDB、
  ld.lld、Clang 和 bindgen。不能据此判断其他安装路径。
- Windows Kits/10 有 22621、26100 的 x64 signtool，指定位置未见 km/ntddk.h、
  x64 ntoskrnl.lib、Inf2Cat 和 kd。工具存在不代表具备可用签名。
- WSL 内核 6.18.33.2-microsoft-standard-WSL2。匹配版本的 build 目录下
  没有 Makefile、生成头、Module.symvers、scripts/sign-file、Rust 内核源码入口或
  vmlinux，配置未知。无法据此判断目标内核的 Rust、模块签名或调试设置。

待 X37/R37 指定 ABI、提供目标与模拟器后核验入口、映射、符号、无堆链接及故障恢复。
待 X38/R38、匹配的开发包、授权签名流程与独立可回滚虚拟机后才验装载、事件、卸载和失败恢复。

## [A] L37 · aca3bd8 增量

按 [本机构建说明](../../compiler/codegen/native/bare/README.md) 在各自目标上生成
minimal、arena 4096、arena 0 三个 ELF。Windows 指定 VS 2022 的 x64 Clang 与 ld.lld，
WSL 用 GNU as 和 ld。仅模拟自己构建的文件，不直接运行目标代码。

1. WSL 对六份产物逐一用 nm -u、nm、readelf -lWr、readelf -SW 和 entry.map 交叉核对。
   无未定义符号或重定位。入口 _start 为 0x100000，代码 RX，0x200000 起 RW。
   Windows/WSL 的 x_entry 分别为 0x100088/0x100081，x_exit 为 0x100080/0x10007d。
   只有两种 arena 产物定义 x_get、x_put。均有符号表，没有 DWARF 行号段。
2. Windows 在工作树 target 下独立放置 Unicorn 2.1.4，用 run.py 分别加载两组文件。
   每组状态与结果依次为 (0,64)、(0,42)、(1,0)，退出栈分别为 0x211000、
   0x212000、0x212000。每次新建 CPU，检查栈恢复和 256 个门。
3. 对两个 minimal 各传 --vector 0、6、31、32、255。前三项状态 2，后两项状态 3，
   返回值全为 0，退出栈 0x211000。只验合成分派和异常终止，不覆盖故障点续跑、
   真实硬件中断、上电或源码级调试。

## [A] L38 · 独立云机只读检查

2026-12-26 Ubuntu 7.0.0-44-generic 的 /lib/modules 对应 build 目录中存在 Makefile、
include/generated/utsrelease.h、Module.symvers 和 scripts/sign-file，未见 rust/kernel/lib.rs
或 vmlinux。启动配置启用 RUST、MODULES、MODULE_SIG、DEBUG_INFO、KGDB，
MODULE_SIG_FORCE 未设置。配置不证明当前签名策略或可调试性。仅检查先决条件，
共享云机不得当成可回滚的驱动测试机。未构建、签名或加载内核模块。

## [A] L38 · Windows 隔离来宾的 R38 验收

2026-12-27，基线 61060dd。仅核对已记录的证据。本轮用户授权限 Linux 组在指定的断网 Windows 11 测试机内操作，不向其他会话转授。不得在宿主加载、测试或签名驱动。

- 对照正常版与 FailAdd 的原始 SHA256、PDB 标识、签名后 SYS/CAT 摘要和来宾 DriverStore 中实际文件。两个 INF 共用 Root\XloomR38 和版本，每次换版均须恢复隔离基线。签名拒绝、安装命令返回值不能证明注入命中。
- 观察来宾 ETW 中 XR38 数据。正常版每次完整启动产生 1–10 的序号及增量，累计 1、3、6、10、15、21、28、36、45、55，rc、irql 为 0。停止、排空、销毁、卸载分开核实，不能用无设备代替无在途回调。PnP 重启若卸载后再加载，不算同一实例 D0 重入。
- 故障版工作项创建成功后出现 injected add failure before D0，无 ready 或计数，工作项、锁与设备均销毁，stage=0 且 pending=0。还原后再验正常版，确认没有串用故障包。用事件时间戳复核顺序，不把 ETL 原始文件偏移当时间。
- 真实设备、提前停止命中在途回调、同一实例的电源转换、生产签名和 Linux 驱动均不由本轮证明。
