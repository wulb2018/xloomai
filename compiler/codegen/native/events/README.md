# 计数事件的独立模型

2026-12-27 [KMDF 合成设备](kmdf/README.md)已在断网 Windows 来宾完成原版和 Observe 复验。新增 [Linux 外部模块源码与隔离验收说明](linux/README.md)，等待 Linux 组在专用断网来宾构建验证。下文仅记录独立模型和当时环境。

本目录的独立模型用于 [框架边界](../../../../spec/driver-boundary.md) 的隔离验证。仅生成纯数值函数和无外部依赖的状态转换对象。没有内核入口、安装、签名、设备访问、驱动加载或生产授权。

## 构建边界

在隔离工作目录使用本地可信 x。emit.py 固定读取 count.x，检查目标、函数、参数及单次加法，输出 count.h。仅覆盖这个有界算术子集。C 层在加法前检查正输入和 I64 上界。使用平台编译器构建独立对象，不链接到正在运行的内核。

```sh
src=compiler/codegen/native/events
mkdir target/events
python3 "$src/emit.py" --x target/debug/x --target x86_64-unknown-linux-gnu --out target/events/count.h
cc -O2 -ffreestanding -fno-jump-tables -fno-asynchronous-unwind-tables -mno-red-zone -mno-sse -Wall -Wextra -Werror -Itarget/events -c "$src/event.c" -o target/events/event.o
objdump -r target/events/event.o
```

Windows 使用 x.exe、x86_64-pc-windows-msvc 和 Visual Studio 的 x64 Clang，省略 -fno-asynchronous-unwind-tables。独立对象采用相应平台的普通 x64 C 调用约定，不声明满足驱动 ABI。

## 所有权与退出

- event.h 定义的状态由外层持有，首次清零。两端普通目标下为 40 字节、8 字节对齐。四个 I64 起点为 0、8、16、24，两个 32 位状态起点为 32、36。每个实例的所有转换由外层串行化。跨实例代号唯一性也由外层保证。
- PREPARE 要求比上代大的正代号。初始化完毕才 PUBLISH。BEGIN 最多保留一个在途事件，第四参为 1 至 65535 的增量。外层保存受理后的序号，FINISH 第四参必须回送该序号。重复和旧代完成都不计数。X 只看两个数。
- STOP 先停止接收，可重复。外层取消来源并在回调外确认停产后才能发 QUIESCED。直到没有在途借用且已确认停产，RELEASE 才成功。状态转换本身无法证明停产。初始化失败也须停止、撤回已取得对象，外层负责按逆序释放。不得在回调内自等。

## 2026-12-26 观察

Windows Clang 的 COFF 和 WSL GCC 的 ELF 分别提取 347 和 414 字节无重定位代码。在 Unicorn 2.1.4 中独立映射只执行本地构建的转换函数，分别用 Windows x64 和 SysV 参数寄存器，检查返回位置、栈和状态。各 1000 代，每代按序完成 1 至 10 的增量，累计 10000 次，每代总数 55。未发布、忙、越界、旧代、重复完成、停止后投递及过早释放都被拒绝。计数已达 I64 最大值时拒绝新增。以上是串行模型观测，不代表真实中断、并发取消、卸载安全或操作系统压力验收。

两端运行 tools/os8/targets.py 核对环境。Windows SDK 22621、26100 有签名工具，检查位置未找到 WDK 的 ntddk.h、wdf.h、ntoskrnl.lib 和内核调试器。无法确认 KMDF 目标版本、授权签名或可回滚测试机。Ubuntu 的 6.18.33.2-microsoft-standard-WSL2 没有匹配的 /lib/modules 构建树，缺生成头、Module.symvers、签名脚本与隔离客户机配置。真实框架适配、目标编译、签名检查、加载、停产、故障恢复与再加载均受阻。须取得对应目标包、授权和可还原的独立环境后继续。
