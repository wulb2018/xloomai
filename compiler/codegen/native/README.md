# 受信原生构建

在仓库根执行。需要受信本地工具链、Python 3.9 以上、已构建的 x 和目标系统链接器。Windows x64 使用 MSVC，Linux x64 使用 GNU。只构建本机目标。每次指定新目录，失败时丢弃该次输出。

```sh
python3 compiler/codegen/native/build.py spec/native-examples/threads.x --x target/debug/x --out target/native-threads
target/native-threads/program
python3 compiler/codegen/native/build.py spec/native-examples/arena.x --x target/debug/x --out target/native-arena --caller-heap
```

Windows 改用 python 和 target/debug/x.exe。工具直接调用指定的 [x native](../../../spec/native.md)，没有读取外部 JSON 的入口。部署者须先确认源码和构建环境可信。操作按检查结果依次生成 Rust，以 rustc 的目标 C ABI 生成静态库、动态库、汇编和调试信息。checked.json 和带 X 行号注释的 native.rs 供复核。调试器定位生成的 Rust 行。Windows 保留 PDB，Linux 保留 DWARF。静态链接按构建时 rustc 输出的 native-static-libs 追加系统库。

- 导出名为 xn_ 加函数名。以同目录 native.h 为准。I64 按位置传值，末参为可写且对齐的 int64_t 指针。返回 0 才写入。1 表示 ABI 参数错误，2 分配失败，3 线程错误，4 TLS 错误，5 锁错误。无调用方分配器且有 entry 时另生成独立程序，成功打印完整 I64，失败输出状态并以非零码退出。
- 启用 --caller-heap 后所有导出都增加首参 const XNativeHeap *。get 返回空指针表示失败，否则必须提供独占且足量的可写内存。按原上下文、地址、字节数和对齐调用一次 put，包括错位拒绝。回调须支持并发且不能抛出异常，直到本次调用及工作线程退出都必须有效。没有配置时禁止 caller_heap。系统堆仍由目标进程提供。
- 局部资源依声明逆序销毁，移动只迁移所有权。显式 join 和隐式 join_discard 均等待线程结果。提前失败保留首错并等待其余线程。同步对象由引用计数保持，槽使用 Windows TLS 或 Linux pthread 键。卸载前调用方须停止发起调用并等待全部返回。
- 系统服务通过目标线程、TLS、内存分配和同步 API 调用。X 不可指定任意系统调用号。机器操作限 pause 和 lfence。双通道加法检测 SSE2，可用 --scalar 选择逐通道实现。栈对齐和寄存器保存由目标编译器生成。panic=abort，非法外部指针、系统异常、耗尽进程内存等致命故障需进程隔离。产物依赖目标运行库，不需要 xhost。无宿主目标另见 R37。

## 双端核对

threads.x 独立输出分别为 16 和 24，C 静态和动态客户端核对 measure 的 101 次调用，包括 INT64_MAX 返回 -1。另用八参数入口分别做 100 次调用，核对目标汇编入口、共享锁、线程退出与线程局部值。arena.x 在 C 客户端返回 42，正常、空返回和错位共 3 次申请、2 次归还。需要在生产环境单独验证分配器、动态装载和故障隔离。
