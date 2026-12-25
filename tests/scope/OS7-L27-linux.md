# L27 · 离线重建清单与本机安装包检查

基线 `f0ad143`，0.1.0，本机输出在 `tools/release/out/L27-f0ad143`，文件不入库。A 复核下列步骤。保留旧版安装包，批次必须用新名字。仅打包命令行工具，不涉及安装系统服务、发布或签名。

1. 从对应提交的干净独立工作树开始，准备两个 Cargo.lock 对应的本地缓存、工具链及 Rust 许可材料，实际工具包只用根工作区锁文件。Windows 需要 x64 Rust MSVC、VS C++ 和 SDK、Git Bash、Node.js、系统 tar。WSL 需要 Ubuntu、Rust GNU、cc、OpenSSL 开发包、pkg-config、binutils、tar。IntelliJ 插件依赖可选 2024.1 IDE。详见 [原打包说明](../../tools/release/README.md)。
2. 在 Git Bash 运行 `CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2 bash tools/release/pack.sh all L27-local01`，再运行 `bash tools/release/verify.sh all L27-local01`。检查重用批次提前失败，旧包仍存在。核对两份 SHA256SUMS 记录，受限 PATH 下在中文空格目录按入门手册运行建项目、格式、检查及交互步骤。离线依赖缓存必须预置，未承诺压缩包时间戳可复现。
3. Windows x64 Developer PowerShell 用 `python -B tools/release/dependencies.py L27-local01`，同工作树 WSL 用 `python3 -B tools/release/dependencies.py L27-local01`。核对摘要后只读取自建包中三个工具，检查实际机器架构、直接导入库、系统工具版本。独立负对照加载自建临时目录中不存在的绝对库路径，保留返回码缺失的事实。
4. [Windows](../../tools/release/dependencies-windows.json) 11、SDK 26100，ZIP 7570345 字节，常规 DLL 在 System32 可找到，API Set 依赖仅列名。手册声明 Windows 10/11 x64，未在最低版验证。[WSL](../../tools/release/dependencies-linux.json) glibc 2.43，tar.gz 8056033 字节。三程序非弱 glibc 符号最高 2.34，xhost、xtest 需 OpenSSL 3，直接依赖均在缓存。两端手册验证通过。不能推断全部传递或运行期插件依赖、无 Rust 干净机、最低版实机或独立 Linux 已验。发行前复核许可清单中缺原文的项目和 X 许可。
