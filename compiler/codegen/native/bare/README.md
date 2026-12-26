# 长模式无宿主目标

输入为受信本地 X 源文件，由指定的 x 重新检查 [无宿主子集](../../../../spec/native.md)。仅在隔离模拟器中运行自己构建的 ELF。与普通线和宿主版原生库分别构建。要求 x86-64 汇编器及 ELF 链接器，不用目标 libcore、系统标准库、xhost 或动态加载器。

从仓库根运行，输出目录须不存在。Linux 使用 GNU as 与 ld。Windows 使用 python 和 x.exe，另传 --clang 与 --ld 指定 Visual Studio 的 VC/Tools/Llvm/x64/bin/clang.exe、ld.lld.exe。

```sh
b=compiler/codegen/native/bare
python3 "$b/build.py" spec/native-examples/minimal.x --x target/debug/x --out target/minimal
python3 "$b/build.py" spec/native-examples/arena.x --x target/debug/x --out target/arena --arena 4096
python3 "$b/build.py" spec/native-examples/arena.x --x target/debug/x --out target/empty --arena 0
```

## 装载与退出

- entry.elf 从 0x100000 进入。装载者在单核 64 位长模式、特权级 0 提供有效代码段和分页，屏蔽外部中断，按两个 PT_LOAD 恒等映射并将文件尾到内存尾清零。代码只读可执行，0x200000 起状态区可写不可执行。构建后核对入口、段边界、权限、未定义符号和重定位。保留 entry.s 和 entry.map。没有固件、实模式或页表引导。
- _start 建立 64 KiB 栈，调用前 16 字节对齐。X 局部槽最多 48 KiB，不使用红区。栈上的返回值在清理前保存。退出停在 CLI、HLT 循环，RDX 为 0 时 RAX 为完整 I64，1 表示分配失败，2 表示异常，3 表示中断。256 个中断门使用当前 CS。向量 0 至 31 进入异常出口，其余进入中断出口。两类均终止并重设栈，无恢复、嵌套保证或外设应答。
- 默认无堆。--arena 仅为此调用提供固定储区，包含对齐和每块 8 字节元数据。栈顶块可立即归还，非栈顶块的空间保留到本次退出。可加 --allocator-source 指定经审核的目标汇编替代 arena.s。x_get(RDI 字节数, RSI 对齐) 返回 RAX，零为失败。x_put(RDI 地址, RSI 字节数, RDX 对齐) 原路释放一次。使用 SysV x86-64 保存寄存器约定，保持方向标志清零，不用红区或异常展开。替代实现须自行满足剩余栈预算和地址范围。不可把分配器地址作为 X 值传入。
- 普通分配失败逆序归还仍存活的块。处理器故障直接终止，由隔离装载者回收整个映射。

## 模拟执行

在本地独立 Python 环境提供 unicorn 2.1.4，模拟器不链接进目标。run.py 只用于本地可信构建，默认最多 200 万条入口指令，可用 --instructions 提高上限。模拟进程的退出码表示观测是否完成，目标状态读 JSON 的 status。

```sh
python3 "$b/run.py" target/minimal/entry.elf
python3 "$b/run.py" target/arena/entry.elf
python3 "$b/run.py" target/empty/entry.elf
python3 "$b/run.py" target/minimal/entry.elf --vector 6
python3 "$b/run.py" target/minimal/entry.elf --vector 32
```

Windows 和 WSL 分别生成并模拟执行，依次得到状态和值 (0,64)、(0,42)、(1,0)、(2,0)、(3,0)。双分配临时程序在第二次失败及成功返回时均核实分配游标回到起点。模拟器核对栈、IDTR 和 256 个门，--vector 在调用入口前按门地址合成分派，未验证硬件压栈、物理中断、上电或真实设备。
