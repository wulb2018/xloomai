# R03　宿主、后端和包入口的双目标边界

2026-12-25，联合版本 0f2b80b。Windows x64 MSVC 与 WSL Linux x86_64 GNU 原生执行。与 [L03 参照表](OS0-L03-linux.md) 分开计数。下列差异针对现有 X 主线，未把标准库参照项计为已实现。

## 目标与接口

| 入口 | 共同约定 | 平台差异与缺项 |
| --- | --- | --- |
| [代码生成](../../compiler/codegen/src/lib.rs) | 两端 Cranelift 目标均为 x86_64-pc-windows-msvc。指针 I64，host 在前，多结果经隐含结果区。XIR 0.1 构建 v5、0.2 构建 v6。v4 子集拒绝 0.2 | 线内 win64 调用约定在 Linux 同样生效。没有生成 ELF 线或 ARM64 线 |
| [链接](../../compiler/link/src/image.rs) | COFF 经内置 PE 链接器生成 .xs，显式 X_RUST_LLD 可切换，写出前检查镜像 | 这里没有对目标系统任意 C 库的静态链接、SDK 最低版本和调试符号保证 |
| [宿主](../../runtime/core/src/mapper.rs) | 自有映射器核对 x_strand_v0、描述符和 ABI 4、5、6。虚拟时钟测试只接受 v6。内置放行检查接口名、主版和布局，等待型接口要求可等待镜像 | [系统加载器](../../runtime/core/src/loader/windows.rs) 仅 Windows，版本集合相同。Linux 使用自有映射器。两端都仅加载可信镜像 |
| [C29](../../tools/abi/README.md) | x abi 需显式目标。布局、类型宽度和函数调用约定分开验证 | MSVC x64 为 LLP64，long 32 位。GNU x86_64 为 LP64，long 64 位，外部调用遵循 SysV。不能用线内调用约定代替后者。通用外部符号、回调与导出另验 |
| [C33 包与锁](../../compiler/pack/src/lib.rs) | resolve 检查包名和版本。主版本相同且不低于请求，指定 0.x 次版时次版也要一致。锁头 x.lock 1，锁定和离线是独立选项 | 现有依赖锁不证明目标 SDK、系统库和 C 头文件相容。包版本、接口主版、XIR 版本与镜像 ABI 分层核对 |

## 宿主能力与参照差集

| 范围 | 当前入口 | 尚需单独覆盖 |
| --- | --- | --- |
| C02 | [文件夹](../../runtime/files/src/lib.rs) 在授权根下解析相对字符串 | Windows 未配对 UTF-16、盘符与 UNC、Linux 非 UTF-8 名称的无损表示。显示路径不充当授权 |
| C03、C05 | [读取器](../../runtime/files/src/reader.rs) 以显式位置读。Windows seek_read 可改变系统游标，Unix read_at 不依赖共享游标。逻辑位置在交付时更新 | 通用字节流、分散聚集、独占创建、同步持久性及锁 |
| C08 | [程序](../../runtime/core/src/runtime/v5/allowed/programs.rs) 共用授权与工作目录，详细结果保留平台终态 | Windows 退出状态与 Unix 信号分开处理。会话、交互管道与背压仍待实现 |
| C13 | [网络](../../runtime/core/src/runtime/v5/net/mod.rs) 提供经授权的 Http、Live、Socket | 现有 WebSocket 连接与通用 TCP、UDP、监听、半关闭和平台套接字选项分开验收 |

## 测试员 A 可复核的双端实验

1. 临时 sample.x 用下列 UTF-8 源码，LF 结尾。分别用 x build sample.x --out out --xir 0.1 和 0.2，xrt-inspect 查看 out/sample.Example.xs。用 xhost 的 --call-json 调用 1.echo，输入 {"n":7}，两端各两次均返回 7。

```x
/// Example.
strand Example @1 {
    /// Echo.
    tool echo(n: I64) -> I64 {
        return n
    }
}
```

| XIR | ABI | 字节 | 两端相同的 SHA-256 |
| --- | --- | ---: | --- |
| 0.1 | v5 | 2048 | ec8623eb86f1663c766ef6180a5fef6d78f967432133bfc6e923e567b3378364 |
| 0.2 | v6 | 2560 | 2f19f7eb9445628fba87ea25bd0534c9d6afeadf2f93ba7a5ce74a16da8433b2 |

2. 在自建镜像的副本上，仅将 StrandDesc.abi_version 分别写成 3 和 7。两端对两份基线各用 xrt-inspect 和 xhost 验证，每端 8 次均退出 1 并报告版本不符。保留原镜像。没有单独运行 Windows 系统加载器分支。
3. 单独的临时包 x.pack 写 pack sample @1.0.0，x.lock 首行写 x.lock 99。x build 加 --locked --offline，双端均退出 2 并提示未知锁版本。x abi 指定 aarch64-unknown-linux-gnu 也均退出 2，先报不支持目标。另复核现有 t2_p2_path_resolution_diamond_mismatches_missing_and_cycle 与 wa1_v5_and_v6_coexist_and_crosscall_and_v4_rejects_v02。

摘要仅核对此示例与本次工具链。未对任意源码、不同 SDK、跨机部署或所有目标承诺逐字节相同。
