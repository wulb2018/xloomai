# Linux 安装包兼容性测试范围

在仓库根目录用临时目录验证。A2 至 A5 用模拟中间包，不能据此认定真实程序兼容。

| 编号 | 要测什么 | 应该看到什么 |
|---|---|---|
| A1 | 用 Bash 分别对 tools/release 下的 linux.sh、linux-build.sh、smoke-linux.sh、pack.sh、licenses.sh 跑 `bash -n` | 全部退出 0，无输出 |
| A2 | 给 `linux_package.py check` 九个普通文件，含正确提交、三个不同的 x86-64 ELF 头、编译器版本、库要求和三份许可 | glibc 2.28 和允许的库通过 |
| A3 | 分别换提交、缺件、加件、重复、换成链接、错架构、写 glibc 2.34 或 2.4 | 仅 2.4 通过，其余报错且退出码非零 |
| A4 | 同一输入用 `pack` 输出两个不同文件名，检查摘要和归档 | SHA-256 一致，目录与程序 755，其他 644，按名字排序，属主与组为 0，时间取提交时间，旁边的 linux.rustc 和输入一致 |
| A5 | 准备目录的 README.md 改写 glibc 2.34 | 拒绝拼包 |
| A6 | `node tools/release/docs.js <目录> 0.0.0 test <系统>` 分别生成 linux、windows 说明 | Linux 写内核 4.18、glibc 2.28、无需另装 OpenSSL，Windows 写 10 1809 以上（64 位） |
| A7 | Windows 上对比默认许可和指定仅含 LICENSE.txt 的 X_OPENSSL 目录 | 默认结果不变，指定时新增一行 OpenSSL 3.5.10 和对应原文 |
| A8 | Linux 运行 `bash tools/release/linux.sh <源码包> <提交号> <输出目录>`，核对三个程序和 needs.json | 断网编译成功，非弱引用最高 glibc 不超过 2.28，依赖仅含动态加载器、libc、libm、libdl、libpthread、librt、libgcc_s 范围内的库 |
| A9 | Linux 运行 `bash tools/release/smoke-linux.sh <安装包>` | AlmaLinux 8、Debian 12 slim、Ubuntu 22.04、Fedora latest 断网，无缺库，版本、新建、检查、测试和织入成功，得到 `2.get = 6`。AlmaLinux 8 联网取 example.com，得到 `1.status = {"ok":200}` |

A8、A9 通过后才可用此流程发布。
