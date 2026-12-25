# OS2 · Rust 调用本机 C 动态库（168）

2026-12-25。只在 Windows x64 与 WSL2 Ubuntu x86_64 验证本机同步调用。使用 [126 的头文件](reference.h)、[原实现](reference.c)和[原调用方](main.c)，不改动 [C 调 C 参照](README.md)。[Windows 机器结果](dynamic-windows.json) · [Linux 机器结果](dynamic-linux.json) · [A 验收范围](../../tests/scope/OS2-168-linux.md)。

## 离线复现

在工作树根目录运行，需要本机 Python 3.10+、Rust 编译器和 C 工具链。Windows 采用已配置 MSVC x64 的 VS 2022 Developer PowerShell 7。WSL 使用 GCC，若驱动由 root 启动，需有 setpriv 将两个调用程序降为 65534 并禁止提权。无需联网、安装依赖或修改系统加载路径。

```powershell
New-Item -ItemType Directory -Force target | Out-Null
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B -W error tools/abi/dynamic.py $rustc > target/168-win.json
if ($LASTEXITCODE) { throw 'ABI' }
git diff --no-index --ignore-space-at-eol tools/abi/dynamic-windows.json target/168-win.json
```

```bash
source ~/.cargo/env
mkdir -p target
python3 -B -W error tools/abi/dynamic.py "$(rustup which rustc)" > target/168-linux.json &&
git diff --no-index --ignore-space-at-eol tools/abi/dynamic-linux.json target/168-linux.json
```

[驱动](dynamic.py) 在 Windows 的 target 或 Linux 的 /var/tmp 下新建一次性目录。以默认布局、C11 和优化选项编译 reference.c，**同一份目标文件**分别链接入原 C 程序和动态库。Windows 使用 /MT、/DLL 和两个明确的 /EXPORT，Linux 使用 -fPIC、-shared。C 程序须正常退出且 JSON 等于对应 126 快照。随后以 rustc -O -Dwarnings 独立构建[宿主](dynamic.rs)，编译时传入本轮目录和 C 实测布局。每条子进程命令限 60 秒。目录随驱动退出清理，报告不含路径、内存地址、时间或加载器原文。

宿主不接受库名、符号名或外部路径参数。它核对可执行文件所在目录、固定库文件的类型和规范化绝对路径。Windows 使用 LoadLibraryExW 并将依赖搜索限制到 System32，Linux 用 dlopen 的 RTLD_NOW 和本地可见性。只有 abi_transform 和 abi_visit 按头文件原型转换为函数指针。动态查找本身不能检查函数签名。调用前先核对 Rust repr(C) 的大小、对齐、偏移和 c_long 位数。不要将此工具用于未知库。

## 运行结果与差异

| 观测 | Windows MSVC 19.44 / Rust 1.95.0 | WSL GCC 15.2 / Rust 1.100.1 |
|---|---:|---:|
| C long 位数 | 32 | 64 |
| abi_inner 大小 / 对齐（字节） | 12 / 4 | 24 / 8 |
| tag、delta、code 偏移 | 0、4、8 | 0、8、16 |
| abi_record 大小 / 对齐（字节） | 32 / 8 | 48 / 8 |
| id、inner、scale、flags 偏移 | 0、4、16、24 | 0、8、32、40 |
| long 最小值加 9 往返 | -2147483639 | -9223372036854775799 |
| 自建缺文件路径 / 缺导出符号 | Win32 126 / 127 | 两者均有 dlerror 诊断 |

偏移相对直接包含它的结构。按值传入、按值返回后逐字段核对，不比较填充。`returned`、`visit`、`empty`、`invalid` 与各自 C 基准一致。Windows 立即读 GetLastError。Linux 查找前清空 dlerror，查找后立即读取，未用 errno 推断。缺文件时没有句柄，缺符号时未转换或调用缺失项，仍能在已有句柄上查找合法入口并最终关闭。

- A 从 7 开始，同步接收十六进制 `41 00 FF 80 42`，5 次后状态 260682011，输出和 269371387。B 从 4294967295 开始，接收 `03 FF 01`，3 次后状态 4294948294，输出和 4294947653。再给 A 一个 `03`，第 6 次状态 3786175048。每次切换都核对另一上下文未改变。状态和求和均按 32 位回绕。
- 空指针加零长度成功写 0。空指针加非零长度和缺回调分别返回 -1，输出哨兵 99 不变。缺输出也返回 -1。四种边界总回调次数为 0，状态未变。没有传入悬空地址或错误签名。
- 每次构建保留同一二进制，宿主运行两次，每个进程内顺序打开、调用、关闭两轮。两轮结果相同才折叠为 `per_cycle`，两个进程结果相同才折叠为 `per_host`。驱动在两次进程执行前后核对库文件摘要。本轮每端完整重建两次，各端两份报告逐字节相同。

## 生命周期和建议

| 对象 | 实际持有范围 |
|---|---|
| 动态库 | Library 独占本轮句柄。完成同步工作后显式关闭，先取走句柄，检查 FreeLibrary 非零或 dlclose 返回 0。作用域提前退出时 Drop 尝试释放尚持有的句柄。 |
| 符号 | 只在借用库的 exercise 内使用。离开函数后才关闭，下一轮重新查找。 |
| 回调 | 宿主内静态 extern "C" 函数，按字节同步执行。无分配、断言、越界索引或可溢出触发 panic 的算术，不允许展开跨过 C。 |
| 上下文、输入及输出 | 宿主管理，输入只读，回调独占本次可变上下文，输出单独可写，均保持到调用及所有同步回调返回。C 不保存指针，返回后由宿主读取或复用。 |

实测只证明关闭 API 成功、工具不再持有该句柄或使用其符号。操作系统可能仍保留映射，未观察或推断物理卸载。建议 X 绑定把目标 ABI、签名和所属库一起保存，按目标选择 long 和结构布局，显式约定上下文借用、输出有效条件和关闭时机。符号名相同不足以证明兼容。

未验证 X 导入导出、异步或跨线程回调、并发撤销、第三方库、故障隔离、其他架构或独立 Linux。以上目录和签名检查依赖受控的本机构建环境，不能保证对抗外部替换。
