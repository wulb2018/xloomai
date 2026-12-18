# X 运行时

原生镜像宿主运行在 Windows x64 MSVC 上。线镜像包含原生机器码，和宿主共享地址空间。只织入可信来源的镜像。故障隔离能处理线内的 panic、访问违例和栈溢出，无法防止任意原生代码改写宿主内存。

| 包 | 职责 |
|---|---|
| [x_abi](abi/src/lib.rs) | 定义 ABI v4、接口指纹、HostApi、StrandDesc 和 Rust 宏 |
| [x_support](support/src/lib.rs) | 线侧的 no_std 支撑，重新导出 x_abi，提供 panic 处理与内存函数 |
| [x_runtime](core/src/lib.rs) | 宿主侧的加载、生命周期、事务、工具目录、草稿与许可 |
| [x_execution](execution/src/lib.rs) | 与镜像格式无关的调用队列、并行分支、撤销点和预算 |
| [xhost](host/src/main.rs) | 一次织入一组镜像，输出事件并拆出 |

## 在正式仓库根目录运行

```powershell
cargo build --workspace
cargo run -p xhost -- --help
```

在 X 后端交付前，使用同级目录 `../xrt` 中已有的 Rust 源码生成参考镜像。下面的脚本只在 `target/r1-regression` 下生成副本和构建产物。可用 `-Prototype` 指定原型目录，`-Lifecycle` 会适配并运行原有的 44 个用例。正常构建无需原型。

```powershell
.\runtime\rebuild-r1.ps1 -Lifecycle
$images = 'target/r1-regression/target/debug'
cargo run -p xhost -- "$images/bumper.xs" "$images/counter_v1.xs"
```

这里先传消费方。提供方生效后，宿主自动激活消费方。拆出时看 `Deactivated` 的先后顺序，消费方完成撤销后提供方才能释放资源。每个 `Removed` 事件中的 `unmapped: Some(true)` 表示已确认解除映射。

`xhost [--wait-ms N] <线.xs> ...` 按输入顺序织入，每行输出一个事件。全部输入处理完后，最多等 N 毫秒让处于 PENDING 的线收到唤醒，默认 0。该选项无法抢占执行中的原生代码。退出前统一拆出，包括出错之前已经成功织入的线。

| 退出码 | 含义 |
|---|---|
| 0 | 全部生效并正常拆出，或显示帮助 |
| 1 | 镜像加载失败、缺少依赖、等待未结束、断线或未能解除映射 |
| 2 | 参数格式有误 |

## ABI 与宿主约定

- `.xs` 是 PE32+ x86-64 DLL 镜像。默认映射器要求节按 4 KiB 对齐，无导入、TLS 和 DllMain，拒绝同时可写可执行的节。Rust 参考镜像用 `cdylib`、`#![no_std]`、`panic = "abort"` 及 MSVC 的 `/NOENTRY /NODEFAULTLIB` 构建。
- 唯一的 X 入口是 `extern "C" fn x_strand_v0() -> *const StrandDesc`。宿主检查 `abi_version == 4`。Rust 链接器还可能导出内存函数等支撑符号。所有静态描述表和 UTF-8 字符串都须位于镜像内。
- `needs`、`gives` 由键和接口描述组成。可选依赖的键以 `?` 结尾，调用 `get` 时省略后缀。接口名、主版本、字段顺序、规范类型文本、偏移和大小共同决定前缀指纹。提供方可以在尾部追加字段。
- 激活帧按声明的大小分配并清零，非空帧的对齐须为不超过 4096 的 2 的幂。每步返回 DONE、YIELD、PENDING 或错误码。HostApi 的 ctx 只在本线程当前步骤内有效。异步事件源可保留 wake 函数和本次激活的令牌。
- `Runtime::weave` 成功返回线编号，生效与否用 `state` 查询。用 `unweave` 拆一根线，用 `unweave_all` 整体拆出。单根换线用 `reweave`，成组变更用 `transaction`。异步事务以 Committed 或 RolledBack 事件为准。回滚会重新织入旧镜像，旧的可变状态不保留。
- `catalog` 取得带代际号的工具句柄。普通工具用 `call`，需许可的工具用 `preview`、`permit`、`commit`。直接在工作线程使用工具表时，编排线程调用 `settle` 处理故障。

## R2 已接入的宿主机制

- 每次激活使用独立的 FIFO 队列。同一根线的工具、草稿、提交及 `Runtime::execute` 串行执行。织入期间的工具只保留名字，激活成功才可见。拆出时关闭队列，唤醒并拒绝尚未执行的调用，等待当前调用结束后才撤销效应。不同线可以并行。R1 参考镜像通过接口函数指针直接调用其他线的代码时仍需自行同步。
- `Runtime::execute(id, body)` 的外层错误表示执行权不可用。内层由宿主回调返回，失败时撤回本次效应，成功后由该线持有，拆出时逆序执行。回调和逆操作必须避免同步调用本线、构成调用环或进行生命周期编排。
- `Effects::trial` 可以嵌套。子块成功时把撤销操作并入父块，失败时只撤销子块。用 `record` 登记宿主的逆操作或补偿，闭包必须可跨线程持有且不依赖临时借用。
- `Effects::together(count, limit, run)` 按源序号返回结果。固定字段由调用方对应序号，列表分支按输入下标排列。分支返回的普通错误值放在 `Ok(Err(...))` 中，外层 `Err` 表示向外传播，停止领取新项，唤醒 `Branch::wait`，等待执行中的分支退出，再撤回本组效应。短操作用 `Branch::effect` 将生效与逆操作登记串行化。阻塞 I/O 需调用方配合取消。
- 当前调度器使用作用域线程。不写 limit 时，大批长等待任务可能创建与分支数相当的线程。显式 limit 控制线程数，暂时拒绝 0。线程创建失败也会取消并回滚。宿主回调需通过返回值报告错误，Rust panic 不作为 X 错误处理。
- `Budget::charge` 在扣 token 前检查单调时钟，超额时返回 `OverBudget`。`remaining_time` 可供外部请求设置超时。实际模型请求和流式计费尚待接入。

这些机制目前供 Rust 宿主使用，ABI v4 没有变化。X 源码的降级、生成代码的跨线调用与取消点需后续联调。Linux 下可单独执行 `cargo build -p x_abi -p x_execution`，不包含 PE 加载器、故障隔离或 xhost。

## 发布构建和压测

```powershell
cargo build --release -p x_runtime -p xhost
.\runtime\rebuild-r1.ps1 -Release -Lifecycle
$images = 'target/r1-regression/target/release'
.\target\release\xrt-inspect.exe "$images/bumper.xs"
Copy-Item -LiteralPath target/release/xrt-stress.exe,target/release/xrt-leakprobe.exe -Destination $images
& "$images/xrt-stress.exe" 100000 4 mapped
& "$images/xrt-leakprobe.exe" 20000
```

压测和内存探针从可执行文件旁查找 `counter_v1.xs` 和 `bumper.xs`。压测逐轮检查撤销顺序、解除映射、工具表与内存区，并报告进程私有内存的变化。使用 `system` 可对照系统加载器。
