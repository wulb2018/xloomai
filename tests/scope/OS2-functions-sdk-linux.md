# OS2 外部函数与本机 SDK 对照（L08、L09）

在仓库根目录用 Python 3.10+。Windows 用 VS 2022 x64 开发者终端，Linux 用 x86_64 glibc、GCC 和 binutils。先在本机编译 x。以下为 Windows 命令。WSL 换成 python3 和 Linux 版 x 的路径。

```text
python -B tools/abi/functions.py target/debug/x.exe
python -B tools/abi/sdk.py
```

两条命令离线运行，仅在自建临时目录编译和运行。输出 JSON，失败退出非零。SDK 报告含本机包含路径，留在本机。保留报告时可重定向到 target 下。

## L08

合并 spec/abi-examples 的 functions.json 和 visit.json，以两个显式目标分别检查格式 2 的函数名、别名、参数、模式、C 类型、X 签名、返回值和成功码。两端均检查单函数接口可通过 x check，含回调时 X 输出为空且退出 1。

每端只编一次 reference.c，对照 COFF 或 ELF 的 abi_ 外部函数集合。用原 reference.h 编译本机 c-check，再与同一个对象和 main.c 链接。完整结果逐字段对照 windows.json 或 linux.json。两端实测均为 5 次回调，和 269371387，空输入输出 0，非法输入返回 -1 且哨兵 99 不变。增删声明在符号对照失败，返回记录和输出符号位错误在 C11 原型断言失败，另一端目标在预处理失败。另在内存副本替换机器字段为 ARM64 验证拒绝路径，不运行异构代码。

## L09

固定 C 源见 sdk.py 的 SOURCE。用本机 stdlib.h 的 abs 做 C11 原型校验，编译两版自建动态库。JSON 记录生成器和源摘要、命令、宏、数据模型、头文件根目录编号及 SHA-256、直接导入库和工作进程结果。更换 SDK 后重新生成比对。两端实测 CHAR_BIT 为 8，INT_MAX 为 2147483647，size_t 和指针为 8 字节。

| 本机 | 编译器与 SDK | long 字节 | 头文件 | 直接依赖 |
| --- | --- | --- | --- | --- |
| Windows x64 | MSVC 194435214，SDK 10.0.26100.0 | 4 | 15 | KERNEL32、VCRUNTIME140、CRT runtime 和 utility |
| WSL x86_64 | GCC 15.2，glibc 2.43 | 8 | 36 | libc.so.6 |

双端均在隔离启动器不存在时得到 errno 2 并拒绝降级。仅自建可信库用普通子进程。缺库保留加载器消息，版本 1 与缺符号均未进入业务调用。独立进程退出 23 和报告就绪后超时均由父进程回收，后续版本 2 调用 abs(-37) 得到 37。未验证生产沙箱、未知二进制、传递依赖锁定、通用头文件解析或 X 运行时原生调用。
