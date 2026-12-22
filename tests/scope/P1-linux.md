# P1 Linux 原生运行的测试范围

`xhost`、`xtest` 现在可以在 Linux x86_64（glibc）上直接运行 `.xs`，不经过 Wine。两个系统**共用同一份 `.xs`**：Linux 宿主自己映射 PE 镜像，用 Win64 调用约定调用。平台代码在 `runtime/core/src/` 的 `win.rs` / `linux.rs`、`guard/`、`loader/`，其余代码两个系统相同。

判定的总原则：**同一份镜像、同一条命令，两个系统输出的事件和结果相同**，只允许下面"已知差别"列出的不同。

## 先做：放开只在 Windows 上编译的限制

两位测试员的运行时测试写着 `#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]`，在 Linux 上编译成空文件，不报错，也什么都没测。`tests/runner/linux.sh` 最后会提示还有几个这样的文件。请各自在自己的目录里改：

1. 把这个条件换成 `target_arch = "x86_64"`；单个用例前的 `#[cfg(...)]`、`tests/common/` 里的和 `Cargo.toml` 里 `[target.'cfg(...)'.dev-dependencies]` 的条件同样要改。
2. 写死的 `"xhost.exe"`、`"x.exe"`、`format!("{name}.exe")` 改用 `std::env::consts::EXE_SUFFIX`。
3. `r1_a1_both_loaders_accept_valid_v4_image`（A）里 `LoaderKind::System` 的一轮只在 Windows 上跑，Linux 上改为核对 PL6 的错误。

开发者在副本里做过第 1、2 项替换：除第 3 项的用例外全部通过，忽略的 3 项与 Windows 相同。

环境：WSL 或 Linux 里要有 `pkg-config` 和 `libssl-dev`。Rust 参考镜像只能在 Windows 上用 `runtime/rebuild-r1.ps1` 生成，`linux.sh` 会把已生成的带进副本；X 写的镜像在哪个系统上编译都逐字节相同。

## 范围

| 编号 | 负责人 | 范围和判定 |
|---|---|---|
| PL1 | [A] | 同一份镜像的双系统对照。取各里程碑已有的示例镜像，在 Windows 上编译一次，两个系统各运行一次 `xhost`（织入、`--tools`、`--call`、`--call-json`、`--replace`、`--remove`），逐行比较输出和退出码。另查 `x build` 在两个系统上生成的 `.xs` 逐字节相同 |
| PL2 | [B] | 故障隔离。激活、工具、逆操作、条件块里的 panic、野指针、写只读代码页、整数除零、非法指令、特权指令、栈溢出。核对事件里的故障种类和 `镜像+偏移` 与 Windows 相同，出错的线停用，其他线继续运行 |
| PL3 | [B] | 反复出错。同一线程连续出错多次（每一种都要，尤其是栈溢出），多个线程同时出错，256 KiB 小栈线程上的栈溢出，大量短命线程各出错一次后私有内存不增长 |
| PL4 | [B] | 出错后宿主状态完好。线在改动了被调用方保存的寄存器、xmm6–xmm15 和**方向标志**（`std` 指令）之后出错，宿主随后的计算和内存复制仍然正确。两个系统都要测：Windows 原来不清方向标志，宿主会在之后崩溃，P1 里已修 |
| PL5 | [B] | 不吞宿主自己的错误。宿主代码的空指针、非法指令、栈溢出、外部 `kill -SEGV` 都要让进程按默认方式结束，先前是否发生过线故障不影响结果。栈溢出时仍打印 Rust 的 `has overflowed its stack` |
| PL6 | [A] | 加载。Linux 上 `LoaderKind::System` 返回说明只能在 Windows 上使用的错误，不崩溃，之后默认映射器照常可用。默认映射器对截断、带导入、可写可执行节等镜像的拒绝与 Windows 相同。映射后没有同时可写可执行的页（看 `/proc/self/maps`） |
| PL7 | [A] | 拆出后不残留。反复织入、换线、拆出，私有内存不随轮数增长，`/proc/self/maps` 的条数不增长，影子目录清空 |
| PL8 | [A] | HTTP 和 N2 在 Linux 上的行为：[N1-net-codex](N1-net-codex.md) 的 NP 各项、[N2-remote-codex](N2-remote-codex.md) 的 NR1、NR6–NR8 在 Linux 上各跑一遍，再加 Windows 客户端连 WSL 服务端、WSL 客户端连 Windows 服务端。证书现场生成，用完删除 |
| PL9 | [B] | 其余已有范围在 Linux 上重跑：R1、R2、W1、C1、E1、K1、M5、M6、T3、T4 |

## 已知差别

这些是有意的，不算问题：

| 差别 | 说明 |
|---|---|
| 硬件除法异常 | 线直接执行 `idiv` 时，除零和"最小值除以 -1"在 Linux 上都报"整数除零"，Windows 能分开。X 编译器在除法前自己检查，X 代码不受影响，只有手写的原生镜像能看到 |
| 栈指针被改坏后出错 | Linux 在单独的信号栈上处理，能隔离；Windows 会直接结束进程 |
| 系统错误的文字 | 文件找不到、连接被拒、证书无效等说明来自操作系统，语言和措辞不同。X 层的错误值（例如 `refused`、`denied`）相同 |
| 系统加载器对照 | `LoaderKind::System` 只在 Windows 上有 |
| PKCS#12 的加密算法 | Linux 用 OpenSSL 3，不接受 RC2-40、3DES 等旧算法的 `.p12`。用 OpenSSL 3 生成的默认格式两个系统都能读 |
| 私有内存的数值 | 两个系统的统计口径不同，只比较各自是否增长，不比较绝对值 |

## 开发者已经跑过的检查

2026-12-22，WSL 2 的 Ubuntu 26.04，rustc 1.100.1。这些不代替上面的用例：

- 原型的 44 个用例在 Linux 上 43 个通过，剩下 1 个要求系统加载器。其中拒绝普通 DLL 的用例换成了 WSL 里能读到的路径。
- PL2–PL5 用一次性的探测程序跑过，含 16 个线程各 20 轮、2000 个短命线程；Windows 上同一程序也跑过（不含改坏栈指针的一项）。
- `xrt-stress` 发布版 3 万轮，私有内存变化 0；X 编译的计数器反复织入、换线、拆出 6000 轮，不增长。
- N2：明文回环、TLS、错误的令牌 / 域名 / 根证书、缺凭据、明文连 TLS、20 个客户端同时连、杀掉服务端、同连接换线；Windows 与 WSL 双向各一次。

没有跑过：非 WSL 的 Linux、musl、AArch64、断网和跨公网（后者在 P2）。

## 答疑
