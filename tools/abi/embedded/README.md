# OS2 · C 客户端在本进程内调用 X 镜像（180）

2026-12-25。[Windows 报告](windows.json) · [WSL 报告](linux.json) · [A 验收范围](../../../tests/scope/OS2-180-linux.md)

本工具验证以下调用链。C 可见的符号由 Rust 适配器导出。状态初值、运算和状态更新只在 [state.x](state.x) 中定义。没有实现 X 直接导出 C 符号。

```text
client.c 的 main
  → ledger.h 的定宽入口
  → bridge.rs 里的 Runtime::weave、Tools::bind、Tools::call_within
  → 本轮 x build 生成的 state.Ledger.xs
  → Response::Value → int64_t 输出
```

## 离线复现

在工作树根目录，用 Python 3.10+、本地 Rust/Cargo、已有离线依赖和本机 C 编译器。Windows 采用已配置 MSVC x64 和 Rust 的 VS 2022 Developer PowerShell 7。WSL 需 GCC、项目常用的系统开发包。若驱动以 root 启动，用 setpriv 将客户端和对照程序降为 65534，并禁止提权。

```powershell
New-Item -ItemType Directory -Force target | Out-Null
python -B -W error tools/abi/embedded/run.py > target/180-win.json
if ($LASTEXITCODE) { throw 'C to X' }
git diff --no-index --ignore-space-at-eol tools/abi/embedded/windows.json target/180-win.json
```

```bash
source ~/.cargo/env
mkdir -p target
python3 -B -W error tools/abi/embedded/run.py > target/180-linux.json &&
git diff --no-index --ignore-space-at-eol tools/abi/embedded/linux.json target/180-linux.json
```

[驱动](run.py) 用 `cargo build --offline --locked -p x` 构建本机编译器，分别在两个新目录编译同名 state.x。适配器和对照程序使用临时 Cargo 工作区及根锁文件的副本。只为本工具使用独立编译缓存，Windows 和原生 Linux 路径为 target/abi180，在 WSL 的 /mnt 下运行则为 ~/.cache/abi180-工作树名。每次重新生成 X 镜像、适配器与 C 程序，复用未改变的依赖。运行目录随驱动退出清理。每个客户端或对照进程限 20 秒，单次工具调用配置 3 秒。原型调用链不启动外部 xhost。

## C 合同与信任范围

[头文件](ledger.h) 定义 uint64_t 句柄、uint32_t 选择值、int32_t 状态和 int64_t 整数。输出归 C 持有，非空指针须对齐、独占且可写。只检验空指针，不尝试探测任意地址。适配器仅在成功时写入。客户端从不持有线、槽、堆或运行时对象的地址。

| 入口 | 行为 |
|---|---|
| ledger_create | 只接受本轮正确或错误签名样本的编号。每个实例新建 Runtime。成功才公布句柄，编号严格递增，耗尽时拒绝。 |
| ledger_call | 只识别 change 和 current。current 忽略 C 参数位，实际传入空对象。未知工具或失效句柄在调用前拒绝。 |
| ledger_release | 先使句柄失效，再拆出并核对资源。释放失败也不重新启用旧编号。 |
| ledger_snapshot | 报告本线程活动句柄、织入、拒绝、进入 Tools 调用和完成清理的累计数。 |

[适配器](bridge.rs) 的固定路径和镜像字节来自编译时。织入前核对常规文件与编入的内容。在私有受控目录里只处理本轮可信产物，未解决恶意并发替换。未配置任何程序、网络、目录或密钥授权。绑定时核对线名、版本、ABI v6、空端口和外部需求、无预览、两项实际签名及资源快照。工具说明由 Tools::bind 与镜像交叉检查，描述文本不作为授权依据。工具表借用 Runtime，每次用完即释放，只将普通 I64 结果复制回 C。

[错误镜像](wrong.x) 与正例同名、同版本、同工具名，change 的 delta 为 Bool。它的说明和镜像本身相符，能完成织入和 Tools::bind，但与 C 要求的 `(delta: I64) -> I64` 不符。适配器在工具执行前返回签名错误并拆出。现有 Tools 入口须先激活再绑定，因此这里不能证明不可信镜像可在织入前安全检查。不能靠工具说明实现进程隔离。

普通失败以状态值返回。0 成功，1 空输出，2 句柄无效，3 未知工具，4 签名不符，5 运行时或结果错误，6 清理未确认，7 非固定来源。Rust 使用 panic=abort，不允许异常跨 C 展开。内部 panic 会中止进程。原型未针对任意输入定义溢出恢复策略，调用方只使用已选定的安全范围。

## 实测

Windows MSVC 19.44 / Rust 1.95.0、WSL GCC 15.2 / Rust 1.100.1。两端各独立重建两次，每次两轮。端内报告一致，跨端只有目标和编译器版本不同。每轮先跑[有 main 的 C 客户端](client.c)，再把成功调用的实例标识、工具和输入提交给[独立 Rust 对照程序](oracle.rs)。对照程序在新实例上直接用 Tools 调用同一镜像，不接收预期答案。12 个整数逐项相等。这能核对 C 边界与实例路由，双方共用 X 编译器和运行时，不能单独证明它们没有共同缺陷。

| 操作 | 结果 |
|---|---|
| A、B 交错 | A 初值 11，输入 4294967301 得到 12884901914。B 仍为 11，输入 -23 得到 -58。 |
| 只读和失败 | A 连读、未知工具和空输出写请求后再读均为 12884901914。输入 -4294967302 得到 8，B 仍为 -58。 |
| 创建 C 实例 | 释放 A 后重复释放失败。创建新的 C 后，旧 A 仍不能写入或释放。C 初值 11，输入 7 得到 32。B 保持 -58。 |
| 失败清理 | 不存在的句柄、未知来源、签名不符、缺输出和失效句柄均被拒绝。有输出的错误路径保留哨兵。签名拒绝后织入 1、调用 0、清理 1、活动 0。 |
| 最终清理 | 含错误样本共织入 4、清理 4、活动 0。拆出后线已消失、线数与线内存区字节归零、无待处理工作、资源快照回到默认值。释放 Runtime 后检查影子目录已消失，进程结束后临时运行区为空。 |

## 对后续生成绑定的建议

- 目前手写每个工具的 C 选择值、Rust 名称与签名核对、参数构造和结果解码。可以从核对过的签名及工具说明生成定宽声明、参数名称、JSON 编解码、预览分支和合同一致性检查。对外编号要有稳定分配规则，不能随工具排序变化。
- 镜像信任、权限、超时、句柄归属、关闭与失败清理属于宿主策略。新增工具前要明确结果所有权、错误映射和哪些效应可以执行。此原型的状态 5 合并了多类错误，没有提供通用诊断 ABI。
- 仅覆盖单线程、同步、固定镜像、普通整数。未验并发、跨线程句柄、直接原生导出、第三方库、隔离、崩溃恢复或独立 Linux。
