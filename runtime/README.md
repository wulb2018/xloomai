# X 运行时

[环境检查与启动探测](environment.md) · [系统能力逐项复核](coverage.md)

嵌入者可以用[静态原生适配器](core/native/README.md)向指定依赖放行已链接的同步 C 函数。
嵌入者也可以为指定依赖建立[实时 Events 提供方](core/events.md)，等待通知后再领取消息。
用[环境快照](core/environment.md)单独放行应用启动信息与子进程变量。

原生镜像宿主运行在 Windows x64（MSVC）和 Linux x86_64（glibc）上，两个系统使用同一份 `.xs`。Linux 上编译前要安装 `pkg-config` 和 `libssl-dev`，系统加载器只有 Windows 上能用。线镜像包含原生机器码，和宿主共享地址空间。只织入可信来源的镜像。故障隔离能处理线内的 panic、访问违例和栈溢出，无法防止任意原生代码改写宿主内存。

| 包 | 职责 |
|---|---|
| [x_abi](abi/src/lib.rs) | 定义 ABI v4 / v5 / v6、接口指纹、宿主操作、线描述符和 Rust 宏 |
| [x_support](support/src/lib.rs) | 线侧的 no_std 支撑，重新导出 x_abi，提供 panic 处理与内存函数 |
| [x_runtime](core/src/lib.rs) | 宿主侧的加载、生命周期、事务、工具目录、草稿与许可 |
| [x_execution](execution/src/lib.rs) | 跨平台调用队列、并行分支、效应账本、预算、分层字段和逐值回收 |
| [x_agent](agent/src/lib.rs) | 校验工具说明，按 XIR 布局编解码 JSON，封存草稿并签发一次性许可 |
| [x_keys](keys/src/lib.rs) | 存取由宿主保管的 key，IDE 和 xhost 共用 |
| [x_files](files/src/lib.rs) | 只在用户放行的一个文件夹里读写，放进回收站 |
| [x_mic](mic/src/lib.rs) | 从系统默认的麦克风录音，给 IDE 的语音输入用，现在只支持 Windows |
| [x_shell](shell/src/lib.rs) | 运行一条命令，给 IDE 的智能体用 |
| [x_pdf](pdf/src/lib.rs) | 看 PDF 的页数、文字和画面，给 IDE 的智能体用，现在只支持 Windows |
| [xhost](host/src/main.rs) | 织入镜像、调用整数和 JSON 工具、事务式换线和拆出，输出生命周期事件；`--control` 时一直运行，从标准输入收命令 |

## 在正式仓库根目录运行

```powershell
cargo build --workspace
cargo run -p xhost -- --help
```

给 `--allow-read`、`--allow-write`、`--allow-program`、`--allow-manage`、`--allow-project` 和 `--allow-insert` 传参时，把授权对象和路径放在同一个系统参数中。宿主只按第一个等号拆分，左侧线名及依赖键须是文本，右侧路径保留原始系统单元，包括空格和后续等号。文件夹和程序的提供方仍要求能用文本表示的路径。调用方应直接传原始路径，不能先用显示文本代换无法表示的字符。名字里的合法 U+FFFD 就是该字符本身。

使用同级目录 `../xrt` 中已有的 Rust 源码生成参考镜像。下面的脚本只在 `target/r1-regression` 下生成副本和构建产物。可用 `-Prototype` 指定原型目录，`-Lifecycle` 会适配并运行原有的 44 个用例。正常构建无需原型。

```powershell
.\runtime\rebuild-r1.ps1 -Lifecycle
$images = 'target/r1-regression/target/debug'
cargo run -p xhost -- "$images/bumper.xs" "$images/counter_v1.xs"
```

这里先传消费方。提供方生效后，宿主自动激活消费方。拆出时看 `Deactivated` 的先后顺序，消费方完成撤销后提供方才能释放资源。每个 `Removed` 事件中的 `unmapped: Some(true)` 表示已确认解除映射。

`xhost [--wait-ms N] <线.xs> ...` 按输入顺序织入，每行输出一个事件。每次调用工具前和最后一次操作后，最多等 N 毫秒让挂起的激活、条件块和静止点动作完成，也等线要用的共享区出现，默认 0。该选项无法抢占执行中的原生代码。退出前统一拆出，包括出错之前已经成功织入的线。

## E1 计数器

编译 [X 版计数器和消费方](host/demo/counting.x)，消费方先到。以下命令在正式仓库根目录执行。

```powershell
cargo build -p x -p xhost
./target/debug/x.exe build runtime/host/demo/counting.x --out target/e1
./target/debug/xhost.exe target/e1/counting.Bumper.xs target/e1/counting.Counter.xs --tools --call 2.get --call 1.bump=7 --replace 2 target/e1/counting.DoubleCounter.xs --call 2.get --call 1.bump=3 --remove 1 --call 2.get
```

| 操作 | 观察结果 |
|---|---|
| 先织入 Bumper，再织入 Counter | Counter 生效后，Bumper 预置 1000。读取得 1000 |
| 增加 7 | 得 1007 |
| 替换为 DoubleCounter | 消费方撤回旧预置并重新绑定。新计数器从零开始，预置翻倍，读取得 2000 |
| 增加 3，随后拆出 Bumper | 增加后得到 2006。拆出撤回预置，最后读取得 6 |

编号按命令行织入顺序从 1 开始，和事件里的运行时 id 分开。换线沿用原编号，拆出后不再分配该编号。镜像和操作可交错出现。`--tools` 列出仍在场的 ABI v5/v6 镜像声明的工具。`--call 编号.工具[=整数]` 只接受返回 I64 的零参数或单 I64 参数普通工具。更复杂的参数、草稿和提交见 [Relight 宿主示例](core/examples/relight.rs)。参数、镜像或调用失败后仍会清理已织入的线。

| 退出码 | 含义 |
|---|---|
| 0 | 全部生效并正常拆出，或显示帮助 |
| 1 | 镜像加载失败、缺少依赖、等待未结束、断线或未能解除映射 |
| 2 | 参数格式有误 |

## ABI 与宿主约定

- `.xs` 是 PE32+ x86-64 DLL 镜像。默认映射器要求节按 4 KiB 对齐，无导入、TLS 和 DllMain，拒绝同时可写可执行的节。Rust 参考镜像用 `cdylib`、`#![no_std]`、`panic = "abort"` 及 MSVC 的 `/NOENTRY /NODEFAULTLIB` 构建。
- 唯一的 X 入口是 `extern "win64" fn x_strand_v0() -> *const StrandDesc`。宿主检查 `abi_version == 4`。Rust 链接器还可能导出内存函数等支撑符号。所有静态描述表和 UTF-8 字符串都须位于镜像内。
- `needs`、`gives` 由键和接口描述组成。可选依赖的键以 `?` 结尾，调用 `get` 时省略后缀。接口名、主版本、字段顺序、规范类型文本、偏移和大小共同决定前缀指纹。提供方可以在尾部追加字段。
- 激活帧按声明的大小分配并清零，非空帧的对齐须为不超过 4096 的 2 的幂。每步返回 DONE、YIELD、PENDING 或错误码。HostApi 的 ctx 只在本线程当前步骤内有效。异步事件源可保留 wake 函数和本次激活的令牌。
- `Runtime::weave` 成功返回线编号，生效与否用 `state` 查询。用 `unweave` 拆一根线，用 `unweave_all` 整体拆出。单根换线用 `reweave`，成组变更用 `transaction`。异步事务以 Committed 或 RolledBack 事件为准。回滚会重新织入旧镜像，旧的可变状态不保留。
- `catalog` 取得带代际号的工具句柄。普通工具用 `call`，需许可的工具用 `preview`、`permit`、`commit`。直接在工作线程使用工具表时，编排线程调用 `settle` 处理故障。

## R2 已接入的宿主机制

- R2 的每代实例使用独立的 FIFO 队列。同一根线的工具、草稿、提交及 `Runtime::execute` 串行执行。织入期间的工具只保留名字，激活成功才可见。拆出时关闭队列，唤醒并拒绝尚未执行的调用，等待当前调用结束后才撤销效应。不同线可以并行。R1 参考镜像通过接口函数指针直接调用其他线的代码时仍需自行同步。
- `Runtime::execute(id, body)` 的外层错误表示执行权不可用。内层由宿主回调返回，失败时撤回本次效应，成功后由该线持有，拆出时逆序执行。回调和逆操作必须避免同步调用本线、构成调用环或进行生命周期编排。
- `Effects::trial` 可以嵌套。子块成功时把撤销操作并入父块，失败时只撤销子块。用 `record` 登记宿主的逆操作或补偿，闭包必须可跨线程持有且不依赖临时借用。
- `Effects::together(count, limit, run)` 按源序号返回结果。固定字段由调用方对应序号，列表分支按输入下标排列。分支返回的普通错误值放在 `Ok(Err(...))` 中，外层 `Err` 表示向外传播，停止领取新项，唤醒 `Branch::wait`，等待执行中的分支退出，再撤回本组效应。短操作用 `Branch::effect` 将生效与逆操作登记串行化。阻塞 I/O 需调用方配合取消。
- 当前调度器使用作用域线程。不写 limit 时，大批长等待任务可能创建与分支数相当的线程。显式 limit 控制线程数。线程创建失败也会取消并回滚。宿主回调需通过返回值报告错误，Rust panic 不作为 X 错误处理。
- `Budget::charge` 在扣 token 前检查单调时钟，超额时返回 `OverBudget`。`remaining_time` 可供外部请求设置超时。实际模型请求和流式计费尚待接入。

### 织入计划和条件块

在运行过上面的参考镜像脚本后，执行 `cargo run -p x_runtime --example overlay`。示例让面板等级随 counter 和 gate 的出现从 1 升到 3。撤走 counter 后两层依次退出，等级回到 1。外部将它改成 4 之后再整体拆出，面板会保留 4。见 [示例源码](core/examples/overlay.rs)。

通过 `Runtime::weave_with(path, &plan)` 附加 [Plan](core/src/plan.rs)。批量操作用 `Change::InsertWith` 和 `Change::ReplaceWith`，预检以变更后的配置为准。异步事务还会保留旧版本回滚时需要的占用。普通 `weave` 和 `Replace` 使用空计划。

- `Plan::write` 登记字段。用“依赖键.字段名”标识位置。同一运行时内独占冲突报 X0820，叠加写入方共享同一个 `Field` 的克隆。每次 `Context::write` 按固定宽度写入并登记撤销。撤掉中间层时保留上层，外部通过 `external_write` 接管的值在拆出时保留并产生 Drift 事件。
- `Plan::act` 列出所用的依赖键、操作名和 commutes 声明。未声明可交换的操作按提供线独占，冲突报 X0821。若多个键指向同一根线，提供方到达时也会检查。
- `on_weave` 在原生织入完成、发布调用队列前运行。`during` 的路径从外到内列出条件键。每层分别登记，外层的体执行完成后内层才能进入，外层挂起时内层仍须等待。这样内层读取的捕获值已初始化。退出时内层先撤。路径里的可选端口只在对应块内可用，键的增减不重启主织入体。未交给计划管理的 v4 可选端口保留原有的重新激活行为。织入和条件块可以用 `Context::trial` 嵌套撤销点，不允许登记延迟 fire。
- `during_steps` 为每次进入新建一个保存进度的闭包。每一步返回 `Poll::Ready(Ok(()))` 表示完成，`Poll::Ready(Err(...))` 使线失败。等待时克隆当前步骤的 `Waker` 交给事件源，返回 `Poll::Pending`。主动让出时可先调用 `wake_by_ref()`。旧步骤的唤醒不会推进新步骤。
- 等待期间当前线保持执行权，其他线可以继续推进。用编排线程的 `run_until` 等待完成，避免在该线程同步调用挂起的线。拆出或条件失效时，运行时丢弃未完成的帧，并逆序撤销各步已登记的效应。事务中的新成员仍在等待时，旧版本会保留到事务结束。

### 调用、撤销与内存

- `Runtime::execute_with` 提供调用上下文。通过 `cx.provider(key)` 取得当前可见的提供方，`Provider::call` 和 `call_in` 在其队列内执行宿主闭包。调用方负责把逆操作记入自己的账本。分支内用 `call_in`，取消时会唤醒排队的分支。执行中的分支在等待点用 `Branch::wait` 或 `cancelled` 检查取消。
- `Context::together` 接受动态有符号 limit。非正值或 `Branch::fail` 会让整根线断线，并记录 Fault 事件。单独使用 `Effects::together` 时没有所属线，调用方负责处理返回的 GroupError。宿主调用 `fail` 后应立即退出当前回调。
- 在调用中用 `Effects::after_quiet` 或 `Branch::after_quiet` 登记动作。编排线程用 `settle` 推进一次，或用 `run_until(timeout, |rt| !rt.has_pending())` 持续等待。未决事务、未完成的激活和忙碌队列会推迟执行。队列空闲时会唤醒编排线程。未执行的动作随失败的块或被拆出的线丢弃。静止时按跨线登记序号执行，返回的补偿在实际执行时记入本线账本。
- `cx.temporary` 随调用结束释放，`cx.memory` 属于本次激活。用 `Owner::block` 为每个块或循环轮次创建临时主人。通过 `copy` 得到值句柄，`replace` 和 `remove` 立即更新可见值。由 `Owner::activation()` 登记的旧读者全部离开后才回收旧内存。错误主人或失效句柄不能读取、修改已有值。`live_region_bytes` 合计原生内存区与这些主人持有的数据字节。

## C1 生成的 ABI v5 镜像

[后端运行说明](../compiler/codegen/README.md)给出了编译和织入命令。Windows 和 Linux 生成的镜像相同，都可以直接用本机的 xhost 执行。

- v4 头部、HostApi 和 Rust 参考镜像保持原约定。v5 沿用头部前缀，加载器先检查版本和对应的描述符范围。宿主通过 `Runtime::image_info` 返回复制出的类型、工具签名和膜信息。两种 ABI 的接口调用不能混用。
- v5 的分步激活、during、工具和跨线入口各用自己的调用上下文。帧、线主人和调用主人在挂起期间都保留。子调用的返回值和并行分支结果共享调用方的临时主人，act 的持久返回值由调用方的线主人保存。拆出先等在途调用，再撤销、释放内存并卸载。
- `Runtime::invoke_tool_v5` 是面向可信宿主的 unsafe 参数记录接口。传入参数、结果大小及嵌套指针必须符合 XIR 第 3 节。普通结果在 `ToolOutput` 有效期内读取。草稿保留原始参数和临时主人，`apply_v5` 消耗草稿并核对代际。原有的 v4 整数工具目录仍独立使用。
- `Plan::input` 绑定只读输入，`Plan::write` 绑定写占用，按 `依赖键.字段名` 匹配。一块膜的字段要么全部手工绑定，要么都不绑定。未手工绑定时，v5 和 v6 宿主按 `from shared` 打开 SDK 创建的共享区，用 XIR 类型表核对范围，按共享区名及字节范围检查占用；共享区还不存在时，线等着它出现。读 Bool 时规范化副本，拆出用原始字节比较并恢复。示例和平台要求见 [M6 共享内存与 SDK](../membrane/README.md)。
- 预算计时使用单调时钟。原生适配器可通过 `charge` 把实际 token 用量扣到每一层 pay。示例的本地服务没有模型账单。取消和超时在等待点、调用边界、循环里处理，见“Q1 循环停得下来”。

## W1 可等待的调用

`x build` 默认按 XIR 0.2 生成 ABI v6 镜像，`--xir 0.1` 保留 v5 路径。宿主继续通过 `invoke_tool_v5` 和 `apply_v5` 调用，`image_info` 的 `abi_version` 和 `stateless` 可区分版本与执行方式。v5 的同步入口仍可能阻塞。v6 的普通等待在真正挂起时交还执行权，就绪后重新排队。`hold`、`trial` 和撤销期间保留执行权。YIELD 只让出工作线程。无状态线跳过串行队列，仍登记在途调用。

启动时先执行至首次等待。Rust 宿主可用 `run_until` 推进织入和条件变化。`xhost --wait-ms` 仍会在调用前等待所有挂起的编排，观察同一根线在等待期间接纳调用时请直接使用 Rust 接口。工作池按进程可用的逻辑核数建立。计时器、分支和挂起调用共用就绪队列。分支沿用块开始时的快照，挂起的分支仍占用并发名额。拆出先取消并等在途激活清理完毕，再释放镜像。

以下命令在仓库根目录运行。用配套的报价服务连接手写的 Clock 和 Till。价格为 12，结算后两份报价加已售金额为 36。

```powershell
cargo build --offline -p x -p x_codegen
./target/debug/x.exe build runtime/core/examples/shop.x --xir 0.2 --out target/w1
./target/debug/xir-build.exe spec/xir-examples/clock.xir target/w1/clock.xs
./target/debug/xir-build.exe spec/xir-examples/till.xir target/w1/till.xs
cargo run --offline -p x_runtime --example till -- target/w1
```

## Q1 循环停得下来

不等待的死循环也能停：调用被取消、`pay … within …` 到时间、`together` 的另一项出错、线要拆出或者换版本时，正在循环的代码在下一圈停下，已经做过的 `do` 照常撤销，和在等待点取消一样。规则见 [`spec/xir.md`](../spec/xir.md) 8.5。

- **怎么做的。** 生成的代码每圈读一次 `Host::tick`，平时是 0。有线的代码在执行时，一个线程每 20 毫秒把它置成 1，循环看到以后调用宿主的 `loop`，由宿主决定要不要停。没有线的代码在执行时，那个线程睡着，不耗电。
- **代价。** 循环里只要做一点计算就量不出来。什么都不做的空循环，每圈多约 0.1 纳秒。
- **一次调用的时限。** 控制命令 `call` 写 `limit_ms`，嵌入式宿主用 `x_agent::Tools::call_within` 或 `Runtime::invoke_tool_within`。时间从发出时算，排队也算在内。
- **织入时和条件块里的死循环**会占住编排，别的线织入不了也拆不掉。`--control` 和有时限的换线不会这样：编排只等它一小会儿就去做别的，换线到 30 秒照常退回。嵌入式宿主用 `Runtime::set_weave_patience` 打开。
- **一直在计算的任务**占住工作线程时，另开一个顶替，算完就退出。最多顶替 256 个，再多的时候别的任务要等。

停不下来的，还是只能结束进程：

- 撤销的代码（`backward`、`compensate`）里的死循环。撤销要做完，不能停在半路。
- 没有循环、一直调用自己的递归。它很快用完栈，这根线断线；调用次数很多但是不深的，要等它做完。
- 这次改动以前编译的镜像，重新编译就好。新镜像不能放到旧宿主上，旧宿主会拒绝。

## 栈和内存上限

`xhost` 在镜像前接受 `--stack` 和 `--memory`，`x run` 可在 `--` 前写这两项，`x build --exe` 会把它们写进程序文件。大小用数字加小写的 `k`、`m` 或 `g`，每级相差 1024 倍。例如在仓库根目录运行 `x run examples/pick --stack 64m --memory 512m -- --help`。

- 每个执行线代码的线程默认用 16 MiB 栈，允许从 1m 到 1g。递归用完栈时线断开，报 `stack overflow` 和源码位置。
- `--memory` 限制一个运行时内各根线合用的内存，最少 1m，默认不限。申请新块超过上限时，那根线断开。释放后，其他线可以继续申请。镜像、栈、宿主缓冲和存盘时复制的数据不占这份额度，迁移数据时线用的临时内存仍受限。撤销做过的事时，同一运行时里的所有线都只计用量，暂不受上限约束。最后一个撤销结束后，上限恢复。
- 嵌入时，在第一次运行前用 `x_runtime::set_stack` 设置新线程的栈字节数，用 `x_runtime::thread` 建线程。用 `Runtime::limit_memory` 设置内存上限。Rust 宿主的 `Owner` 自身只计数，它占用的字节会减少线的可用额度。`Runtime::live_region_bytes` 也统计存盘副本，读数可能高于上限。

## Q2 断线说出在哪一行

断线的原因前面带着位置，例如 `ledger.x:42：列表的下标越界`。规则见 [`spec/xir.md`](../spec/xir.md) 13.12：从断线的地方往调用者找，取第一个知道位置、又不在标准库里的；都在标准库里时取最里面的。

- **给程序读的位置**另外单独给：`Event::Fault` 的 `at`（`x_runtime::Place`），`Runtime::fault_place`，`--control` 的 `fault` 事件和 `call` 的回答里的 `"at":{"file":"./ledger.x","line":42}`。`file` 按规范写，根包的文件开头有 `./`；原因文字里不写 `./`。
- **是断线的那根线的位置。** 调用别的线，对方断线时，调用方得到的还是“调用已取消”，位置在对方的 `fault` 事件里。
- **怎么做的。** `x build` 在镜像里放一张“机器码 → 文件和行号”的表，平时不读，不影响速度。断线那一刻顺着栈记下一层层的返回地址，最多 256 层，回到宿主以后再查表。表的格式写在 `x_abi::v6::LINES`。
- 没有这张表的镜像照常能用，只是没有位置：以前编译的，手写的 XIR 没有写 `at` 的，XIR 0.1 的。
- 镜像大小几乎不变：表占几百字节到几 KB，同时把报错的代码改成每个镜像一份，省下来的差不多。

## M5 模型工具

`x build` 为有工具的线生成 `单元名.tools.json`。织入、换线时宿主从原始镜像路径旁读取这份说明，并随该版本保存。运行中改文件不会改变已加载的说明。请将镜像与说明作为同一份可信构建产物部署。

镜像可以记下说明文件的 SHA-256（表项 `TOOL_DOC`，格式见 `x_abi::v6::TOOL_DOC`，由 `x_codegen::build_with_tools` 写入）。宿主把说明读进内存一次，核对和解析用同一份字节。结果在 `Runtime::image_info` 的 `tool_pairing`：

| `ToolPairing` | 什么时候 | 模型工具 |
|---|---|---|
| `NoTools` | 镜像里没有工具 | 没有 |
| `Verified` | 镜像记了摘要，和文件相同 | 能用 |
| `Mismatched` | 镜像记了摘要，文件不是那一份，哪怕只差换行 | 不能用，请重新运行 `x build` |
| `Missing` | 有工具，但找不到或者读不了文件 | 不能用 |
| `Unrecorded` | 镜像没有记摘要：以前编译的，或者是 ABI v5 | 能用，但核对不了。`xhost` 用到它的模型工具时在标准错误提示一次，`--control` 暂不提示 |

- 不能用时，`Tools::bind` 返回 `ImageInfo::tool_document_error` 的原因，`tool_document` 是空的。线照常织入，原生调用和别的线对它的调用都不受影响。换线、装插件也一样，新版本不会沿用旧版本的说明。
- `--call-json`、`--tools-json` 遇到 `Mismatched`、`Missing` 会写出原因并以非 0 退出。`--tools-json` 仍会先列出其余的线。
- 这只保证说明和镜像是**同一次编译**产生的，不是签名，不能证明来源：能同时改两个文件的人可以重算摘要。
- 旧宿主不认识这一项，会拒绝整个镜像，所以宿主要和编译器一起更新。

在仓库根目录使用 PowerShell 7。单引号内是传给程序的完整 JSON 参数。

```powershell
cargo build --locked -p x -p xhost
./target/debug/x.exe build runtime/host/demo/counting.x --out target/m5/count
$counter = 'target/m5/count/counting.Counter.xs'
$bumper = 'target/m5/count/counting.Bumper.xs'
./target/debug/xhost.exe $counter $bumper --tools-json
./target/debug/xhost.exe $counter $bumper --call-json '2.bump={"by":7}' --call-json '1.get={}'
```

单独使用 `--tools-json` 时，标准输出是一份含 `strands` 的 JSON，生命周期事件写到标准错误。目录只显示已激活且通过核对的工具。调用仍按织入编号，跳过某根线不重排编号。说明无法解析，或者签名等内容与镜像不符时，这根线不列出，原因写到标准错误。说明不能用时，原生 `--tools`、`--call` 和 Rust 接口仍可用。计数器的两次结果均为 1007。

```powershell
./target/debug/x.exe build spec/examples/acme_canvas --out target/m5/art
./target/debug/x.exe build spec/examples/photo_tools --out target/m5/art
$canvas = 'target/m5/art/acme_canvas.MemCanvas.xs'
$relight = 'target/m5/art/photo_tools.relight.Relight.xs'
./target/debug/xhost.exe $canvas $relight --draft-ms 30000 --call-json '2.brighten={"by":16}' --discard 1
```

Relight 返回草稿的编号、画布版本和像素。上例显式放弃。若宿主策略已批准该次操作，可在同一次运行中用 `--approve 1` 提交。编号只在当前进程内使用。未处理的草稿在命令结束时释放。真实交互请用 Rust 接口先展示结果，再根据用户决定签发许可。不要把审批命令交给模型执行。

- 用 `x_agent::Tools::bind(&rt, id)` 核对整根线的说明，`document()` 返回可展示的 JSON，`call(name, json, timeout)` 返回 `Response::Value` 或 `Response::Draft`。参数先按 [agent.md](../spec/agent.md) 检查，实际内存布局只取自镜像。结果解码默认给复制的返回数据和 JSON 值节点合计 64 MiB，可用 `with_read_limit(bytes)` 调整。
- `draft.value()` 展示只读结果。`draft.permit()` 消耗草稿并返回不可复制的许可，`permit.commit()` 消耗许可，调用原代实例的 apply。提交失败不会恢复许可。拒绝时调用 `draft.discard()` 或丢弃句柄。草稿或许可过期、换代、拆出会释放保存的参数、二级缓冲区和临时主人。
- `timeout` 是草稿生成后允许审批和发起提交的时间，`None` 表示不设时限。工具内的 `pay ... within` 独立计算时间与 token 预算。结果里的 `err` 仍作为 JSON 返回。
- `Map` 在宿主内暂用指向键值记录序列的表头，零指针表示空。编译器尚未完整支持映射操作，后续支撑库应统一这项内部约定。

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

## T3 标准库与科学计算器

[Calculator](host/demo/calculator.x) 通过模型工具调用 `std.math`、`std.text` 和 `std.time`。在仓库根目录运行以下 PowerShell 命令。

```powershell
cargo build -p x -p xhost
target/debug/x.exe build runtime/host/demo/calculator.x --out target/t3
$calculator = 'target/t3/calculator.Calculator.xs'
target/debug/xhost.exe $calculator --call-json '1.parse={"s":"-2.5e-3"}' --call-json '1.values={"x":-1}' --call-json '1.power={"base":2,"exponent":10}' --call-json '1.polar={"x":3,"y":4}'
```

`parse` 保留 `Result` 里的数值或错误种类。输入负数时 `values` 的平方根和对数按工具协议编码成字符串 `"NaN"`。幂运算返回 1024。极坐标的半径为 5，角度约为 0.9273 弧度。`unix_ms` 是系统时间，`elapsed_ns` 使用进程内共享起点的单调时钟，连续读数可能相同。给构建命令加 `--xir 0.1` 可以运行 ABI v5 版本。

## K1 状态交接

默认 XIR 0.2 下，`Runtime::reweave`、`Change::Replace` 和 `ReplaceWith` 按实例配对，按名字交接 `keep`。结构相同直接导入，结构变化需要新版本提供来源结构匹配的 `migrate`，否则在旧线退出前拒绝。XIR 0.1 沿用每次初始化的行为。

宿主先停调用、等在途、撤销旧效应，再调用旧镜像的 out。快照拥有独立内存。新版本在 weave 前依次调用 in 或 migrate。快照保留到整批异步激活成功。失败时重装旧镜像，先恢复 keep，再执行旧 weave。依赖暂时离开时也保存 keep，重新激活后 var 仍按初始值重建。快照占用包含在 `live_region_bytes` 中。

在同一进程用 `xhost old.xs --call 1.bump=3 --replace 1 new.xs --call 1.get=0` 可观察交接。请以事件中的 Committed 或 RolledBack 判断挂起事务的最终结果。回滚会给重新织入的旧线分配新编号，用 `Runtime::current(旧编号)` 查现在的编号。

换线时不取消已经执行完的工具调用，结果照常交给调用方。结果可能指向镜像里的常量，所以宿主还拿着 `ToolOutput` 时，旧镜像已经停用但不解除映射，放掉以后的下一次 `settle` 才关闭它并报告 Removed。`unweave` 和 `unweave_all` 不等，调用前要先放掉结果。

## I2 换掉自己

线用 `reweave { replace self with 路径 }` 换成新镜像，规则见 [types.md](../spec/types.md) 8.6 和 [xir.md](../spec/xir.md) 7.6。宿主默认不放行。

```powershell
cargo build -p x -p x_codegen -p xhost
target/debug/x build spec/examples/upgrade.x --out target/upgrade/next
target/debug/xhost --allow-reweave target/upgrade/next target/upgrade/next/upgrade.Counter.xs --call 1.bump --call-json '1.upgrade_to={"path":"upgrade.Counter.xs"}' --call 1.bump
```

第二次 `bump` 由换上的镜像执行，计数经 `keep` 保留，返回 2。在 Windows PowerShell 5.1 里要把 JSON 的双引号写成 `\"`。

- **放行。** `xhost --allow-reweave 目录`，可以重复。嵌入式宿主在织入前调用 `Runtime::allow_reweave`。织入镜像等于在宿主进程里运行其中的任意机器码，所以目录的写权限要和宿主程序一样管好。路径里有 `..`、反斜杠、冒号，是绝对路径，或者经链接离开目录，都按未放行处理。虚拟时钟的宿主一律不放行。
- **登记。** `host.reweave` 当场读入镜像并完成校验、膜绑定、装配检查和 `keep` 预检，之后改动或删除文件不影响这次换线。请求记在调用的账本里，调用失败、取消，`trial` 或 `pay` 撤销时一起作废。
- **换线。** 请求在调用成功后生效，由下一次 `settle` 或 `run_until` 执行。先触发本线已登记的 `after quiet`，再走普通换线的步骤。执行权被占用、本线所在的事务没有结果时，留到下一次推进。宿主如果只调用工具、从不推进，线就不会换；等一个超过 20 毫秒的调用时例外，见“I2 膜的来去和等待”。
- **编号。** 换上新版本和退回旧版本都会得到新编号。`Runtime::current` 接受用过的任何一个编号。Agent 宿主换线后要用新编号重新执行 `Tools::bind`。xhost 的编号不变。
- **结果。** 事件 `Rewoven` 给出旧编号、现编号和失败原因，`error` 为空表示已换成。新版本挂起时要等它激活完才有结果。退回的旧版本从织入体开始就能用 `upgrade.last_failure()` 读到原因，直到下一次登记生效或者线拆出。
- **绑定。** 和 `Change::Replace` 一样，新版本按自己声明的膜和依赖装配，不沿用 `weave_with` 的 Plan。

## I2 由宿主保管的 key

应用要用大模型的 key，但不能看到内容。X 里的写法见 [net.md](../spec/net.md) 3.1，为什么这样定见 [方案](../../design/host-keys.md)。例子是 [ask_model](../spec/examples/ask_model/main.x)。

### 存取

```powershell
xhost key set model --to api.example.com
xhost key list
xhost key remove model
```

- `set` 从键盘读，不回显；标准输入是管道时读第一行。写在命令行里的 key 不接受。同名的直接换掉。
- 每个 key 绑定一个确定的地址，不能用 `*`，没写端口时是 443。
- **Windows** 存进凭据管理器的“普通凭据”，条目名是 `xloom/model`，用户名一栏是绑定的地址。只留在这台电脑上，不随账户漫游。在系统界面里手工改也可以。
- **Windows 的凭据管理器不能同时读写**：有人在读的时候写，刚写的会暂时看不到，再写一次就永久丢了，而且都返回成功。所以 `x_keys` 的每次存取都跨进程排队（互斥量 `Local\xloom-keys`），存和删以后再核对，没写进去就重来，因此存一次约 0.1 秒。别的程序不排队，靠核对来补救。直接调用系统接口的测试也要用这个互斥量。
- **Linux** 默认组存进 `~/.xloom/keys`，其他组存进 `~/.xloom/groups/<组名>/keys`，不加密。新目录权限 700，文件权限 600。文件和目录都必须属于当前用户，不能是符号链接，目录不能让别人写。不读取 `XDG_CONFIG_HOME`，旧位置的 key 不搬也不删，请用 `xhost key set` 重新保存。
- 内容只收可见的 ASCII 字符，8 到 1280 个。太短的会碰巧和回答里别的文字相同，没法遮住，所以不收。手工改过的内容和地址，用的时候会再检查一遍。
- 嵌入式宿主用 `x_keys::Keys`。读出来的 `Secret` 打印时显示 `***`，丢弃时清零。
- 测试用 `--group 别的组名` 或 `Keys::open("别的组名")`，不要动默认的 `xloom` 组，那里可能有用户真正的 key。

### 发请求时填进去

```powershell
xhost --allow-net api.example.com:443 --allow-key ask_model.Model=model ask_model.Model.xs --call-json '1.ask={"text":"你好"}'
```

- **放行。** `xhost --allow-key 线全名=名字`，嵌入式宿主用 `Runtime::allow_key`。默认一个也没有。从别的组读时加 `--key-group 组名`，嵌入式宿主用 `Runtime::use_keys`。
- **发送以前检查**：镜像声明了这个 key，宿主放行了，请求是 `https`，已经存了，请求的主机和端口就是 key 绑定的那个。有一条不满足就不发，应用得到 `NetErr.denied("key 名字")`。原因只在 `Event::KeyRefused` 里，给宿主看。联网本身仍要 `--allow-net` 放行，先查它。
- 主机按请求里写的文本比较，不查域名指向哪里，`localhost` 和 `127.0.0.1` 算两个地址。
- 每次请求现读，不缓存，换掉或删掉 key 马上生效。读的时候不占用线的线程，时间算在请求的 `timeout` 里。
- 重定向到同一个协议、主机、端口时带着 key，到别处时不带。
- 回答的头部、正文，和错误里的地址，原样出现 key 时换成同样长度的星号。压缩过的、改了写法的（例如 Base64）认不出来。
- 占位符写坏了返回 `NetErr.bad_url`。宿主不许设的头部（例如 `Host`）照旧忽略，里面的占位符也不处理。
- **镜像里**每个名字一行，表项 KEY（15），key 是名字，加载时重新检查，可以从 `Runtime::image_info` 的 `keys` 读到。旧宿主不认识这一项，会拒绝整个镜像。
- **主控线换别的线时**，新版本多声明了 key 算权限变多，写成“使用 key 名字”。

## I2 应用改自己的项目

应用读写自己的源码，再让宿主检查、测试、编译。X 里的写法和规则见 [project.md](../spec/project.md)，例子是 [self_update](../spec/examples/self_update/main.x)。

```powershell
xhost --allow-project self_update.Main.app=项目目录 --allow-manage self_update.Main.work=项目目录/build 旧/self_update.Worker.xs 旧/self_update.Main.xs --call-json '2.files={}'
```

- **放行。** `xhost --allow-project 线全名.键=项目目录`，嵌入式宿主在织入前调用 `Runtime::allow_project(线全名, 键, Project::new(目录))`。默认一个也没有。没放行的线，必需的依赖不激活，可选的不进入 `during`。别的线提供了 `Project@1` 时用那根线，拆掉以后回到宿主。虚拟时钟下不能放行。
- **放行意味着什么。** 线能改写项目里的源码，宿主会运行里面的测试。换上编译出来的新版本是另一回事，要再用 `--allow-manage` 或 `--allow-reweave` 放行镜像目录。
- **选项。** `--project-images 目录` 改镜像放的地方，默认是项目下的 `build`；`--x 路径` 指定 `x`，默认和宿主放在一起。嵌入式宿主用 `Project::images`、`Project::tool`、`Project::limits`（时限）。放行时就检查目录和 `x` 在不在。
- **排队。** 同一个目录一次只做一件事，几根线放行同一个目录时也是。在等的可以直接取消；正在运行 `x` 的取消时，结束它和它启动的全部进程，收拾完才算取消；已经开始写的文件会写完。

### 文件

- 能碰的是 `x.pack` 和扩展名为 `.x`、`.md`、`.txt`、`.json` 的文件，扩展名分大小写。`build` 目录、镜像目录、`.` 开头的都不列出，也不能读写。
- 比规范多拒绝几种，都是 `bad_path`：路径中间或末尾是符号链接（Windows 上还有目录联接）；有 `<>:"|?*`、控制字符；以点或空格结尾；`con`、`nul`、`com1` 之类的设备名；在 Windows 上大小写和磁盘上的不同；一次改动里两个路径只差大小写。
- 单个文件 1 MiB。超过的仍然列出，`rev` 是空的，不能读写。最多列 10000 个。
- `rev` 是磁盘上原始内容的 SHA-256。读出来的换行一律是 `\n`；写回去时，原来用 `\r\n` 的保持 `\r\n`，新文件用 `\n`。
- 写的时候先全部检查，再把新旧内容写到项目的 `.x/write-…` 目录，改名以前再核对一次，然后逐个改名。中途出错就恢复，新建的目录也删掉。没能恢复时，那个目录留着，错误里写明是哪些文件。宿主在改名途中被强行结束时不会自动恢复，原来的内容也在那个目录里。

### 运行 `x`

- 命令和输出的格式见 project.md 第 5 节。不给标准输入，环境变量只留 `PATH`、`SystemRoot` 和指向一个新目录的 `TEMP`、`TMP`、`TMPDIR`，运行完删掉。
- 运行前宿主自己看一遍 `x.pack` 里的本地依赖，依赖的依赖也看。有一个指到项目外面，就返回 `denied(路径)`，不启动 `x`。
- 没有下载过的 git 依赖：`check` 和 `run_tests` 里是一条 X0151 的 `Problem`，`build` 里是 `failed`。都不联网。
- 每次编译用一个新的子目录，编号接着现有最大的。`Image.path` 是 `3/app.Worker.xs` 这样的相对路径，能直接交给 `reweave`。没有编译出镜像时把目录删掉。**旧镜像不自动删**，越积越多时由人清理，正在用的、要退回去的不能删。
- 一段文字最多 64 KiB，超过的截断。`failed` 的说明里去掉项目所在的位置。
- 宿主被强行结束时，`x` 和测试也跟着结束：Windows 用作业对象，Linux 用父进程死亡信号。

## I2 主控线替换别的线

应用拆成一根主控线和若干干活的线，主控线请宿主把干活的线换成新镜像，自己不停。写法和规则见 [types.md](../spec/types.md) 8.7，宿主操作见 [xir.md](../spec/xir.md) 7.7，为什么这样定见 [方案](../../design/reweave-other.md)。例子是 [upgrade_other.x](../spec/examples/upgrade_other.x)：

```powershell
xhost --allow-manage app.Main.worker=新镜像目录 旧/app.Worker.xs 旧/app.Main.xs --call-json '2.upgrade_worker={"path":"v2/app.Worker.xs"}'
```

- **放行。** `xhost --allow-manage 线全名.键=目录`，嵌入式宿主在织入前调用 `Runtime::allow_manage`。三样都要对上：哪根主控线、它的哪个依赖、新镜像在哪个目录。默认一条也没有。路径规则和换掉自己相同，新镜像里的线必须和旧的同名。
- **权限变多要人同意。** 宿主比较新旧镜像的声明：联网地址、要用的 key、监听地址、共享内存和其中写的字段、新增的依赖。变多时交给 `Runtime::approve_with` 设置的回调，得到一个 `Approval`，可以先留着，等人看过再 `approve` 或 `reject`，丢掉算不同意。没有设置回调时一律拒绝。xhost 把多要的权限写到标准错误，然后看命令行里紧跟着的是不是 `--approve 序号`。同意也不会超过 `--allow-net`、`--allow-key` 的范围。工具说明里新增的 `pay`、`fire` 只显示，不作为依据。
- **时限。** 新版本 30 秒没有激活就退回，用 `Runtime::set_replace_timeout` 改。等人同意、等 HTTP 请求和远程调用做完的时间不算。
- **干活的线正在执行的调用。** 和别的换线一样（xir.md 6.3）：HTTP 请求和远程调用先做完，其余的在下一个等待点被取消，调用方得到“调用已取消”。
- **什么时候算换好。** 新版本的织入体做完、条件块也做完。条件块可能一直等下去，所以织入体做完 1 秒以后不再等它。这一条对所有换线都适用。
- **退回。** 旧版本重新激活以后才把失败交给主控线，它马上就能接着用。
- **不能换的情况**，返回 `conflict`：键是必需依赖，没有线提供，由远程代理提供；主控线经过别的线间接依赖它；请求来自正在处理的 HTTP 请求或远程调用。
- **还没换完又来一个请求**，返回 `busy`。两个请求几乎同时到，后一个可能已经通过检查，这时返回 `conflict`，写明那根线已经换过了。
- **主控线中途停下。** 还没开始换就作废，已经开始就做完或者退回。
- **记录。** 每次请求有一条 `Replaced` 事件：谁发起、换了哪几根、新旧镜像的 SHA-256、多要的权限、结果。没有放行和找不到镜像的请求没有动过任何东西，不记。

## K2 装插件：线自己插入、拆出别的线

应用里写 `reweave { insert 路径 }`、`reweave { retire 全名 }`，插入和拆出的规则见 [types.md](../spec/types.md) 8.8，宿主操作见 [xir.md](../spec/xir.md) 7.8。例子是 [plugins.x](../spec/examples/plugins.x)：

```powershell
xhost --allow-insert plugins.App=插件目录 plugins.App.xs --call-json '1.install={"path":"plugins.Hello.xs"}' --call-json '1.items={}'
```

- **放行。** `xhost --allow-insert 线全名=目录`，可以写多个，嵌入式宿主用 `Runtime::allow_insert`。默认一条也没有。放行以后这根线能插入目录里的任何镜像，拆掉它自己插入的。路径规则同换掉自己。
- **运行中放行、收回。** 控制命令 `allow`、`disallow` 加 `insert`，嵌入式宿主用 `Runtime::allow_insert`、`Runtime::disallow_insert`。收回只管以后：已经插入的照常运行，那根线还可以拆掉它们。插件自己也要装插件时，要按插件的全名另外放行。
- **要权限的要人同意。** 新的线要联网、用 key、监听、用文件夹、程序、项目、共享内存时，和换线一样交给 `Runtime::approve_with` 的回调，`Upgrade::inserted` 里有它要的权限。普通的依赖不问，那是别的线给它的。换插件的版本时只问多出来的。同意也不会超过宿主放行的范围。
- **文件夹、程序、项目要另外放行。** 没有放行时返回 `conflict`，原因里写明放行给谁。线还没有插入，所以要“提前放行”：命令行直接写 `--allow-read 插件全名.键=文件夹`，控制命令加 `"early":true`。写了 `--allow-insert` 时，不再提醒“没有线 …”，因为它可能以后才插入。
- **一次一个。** 上一个请求没做完时是 `busy`，等人同意也算没做完。这时别的工具照常。
- **等人同意、等 HTTP 请求做完的时候情况变了**，动手以前按当时的样子重新检查。只插入新线时没有线要停下，不等 HTTP 请求。
- **坏掉的插件**（断线、一直没有激活）照样可以拆，可以换成新版本。新版本没起来就退回坏的那个，不再多说一句“没能重新激活”。
- **归属**按插入它的线第一次织入时的编号记，那根线换多少次版本都不变，由宿主命令换掉也一样。宿主拆出那根线时，它装的一起拆。`Runtime::inserted` 列出全部由别的线插入的线。
- **记录。** 每次真正比较过镜像的请求有一条 `Replaced` 事件，除了换掉的 `members`，还有 `inserted`、`removed`。

### 关掉再开

写了 `--versions 文件` 时，插入了哪些线也记在里面，加号开头，一行一根。嵌入式宿主在启动要织入的线都织入以后，调用一次 `Runtime::weave_inserted`，`xhost` 会自己调用。

- 按插入的先后装回来，同一次请求插入的一起装。装回来的线和启动参数给的线一样：缺依赖时等着，起不来时停在故障里，都还归插入它的线，由它来拆。
- 镜像不见了、被改过、目录不再放行、插入它的线这次没有启动、已经有同名的线：不装，事件是 `Reinserted`，`error` 写明原因。记录还在，下次再试。以后又插入了同名的线，就由新的代替。
- 只在自己拆掉时才从记录里去掉。宿主拆出插入它的线时不去掉，下次启动那根线还在，它的插件也要在。
- 插件换了版本（应用给它换的、它自己换的），记录跟着变；宿主命令换的不记。
- 镜像要一直留在原来的位置。

## K2 一种接口几根线：`many`

`need x: 接口@N many` 用 `for` 挨个调用正在运行的、写了 `give … many` 的线，规则见 [types.md](../spec/types.md) 9.6，宿主操作见 [xir.md](../spec/xir.md) 7.9。例子是 [formats.x](../spec/examples/formats.x)。实现在 `core/src/runtime/walks.rs`。

- **不参加普通的配对。** 写了 `many` 的键在镜像里另有 `MANY` 行，`need` 的 `flags` 是 4；读进来以后和别的键分开放（`walks::Ports`）。所以缺了不等，不算依赖，不抢键名，也不能导出给别的机器。
- **名单**在循环开始时定下：接口名、主版本相同，按第一次插入的先后，换版本不改变位置。接口内容对不上的跳过，每一对只在日志里说一次。同一根线有两个相同接口的 `many` 键时只算一次，用写在前面的那个。
- **要停下名单里的线就等循环做完。** 自己换版本、`reweave` 装拆、`Runtime::{unweave, transaction, update}`、控制命令都一样。请求轮到时先登记，新的循环不再列出它，然后等；等的时候不占着编排，别的线照常。请求取消了就又列得出来。
- **不等的情况**：它断线了；遍历它的线这次也要停下，这时先取消遍历的那次调用；`unweave_all`、`stop`。
- **请求从循环里来**，要停的又在名单里：`conflict`，等下去就是互相等。
- **镜像多留一会儿。** 返回值里的字符串常量指在对方的镜像里，而断线的线不等循环就会拆出。所以调用过它的激活结束以前，镜像不解除映射，`Removed` 事件也在那以后。交给宿主的 `ToolOutput` 同样，不管线是换掉的还是拆出的。

## I2 重启后接着用上次的版本

线把自己换掉，或者主控线把它换掉以后，宿主重启时应当用新版本。

- **打开。** `xhost --versions 文件`，嵌入式宿主在织入前调用 `Runtime::remember_versions`。文件可以还不存在。
- **记什么。** 线名、启动参数给的镜像的摘要、现在镜像的摘要和位置。换线成功以后才写，先写到旁边再改名。退回的不写。宿主命令 `--reweave` 换的不记，因为那是人在改启动方式。换回启动镜像时删掉这一行。
- **什么时候不用记录**，改用启动参数给的镜像，并在 `Resumed` 事件里写明原因：启动镜像和记录时不同（人已经换了新的起点）；镜像找不到、被改过；镜像不在 `--allow-reweave` 或 `--allow-manage` 放行的目录里；镜像织入后出故障。最后一种会先拆出它，再织入启动镜像。
- **只对 `Runtime::weave` 有效。** `weave_with` 自己绑定字段，新版本不沿用这份 Plan，所以不看也不写记录。
- **要管好这个文件。** 能改它的人就能决定运行哪个镜像。内容坏了时宿主拒绝启动，不猜。
- 虚拟时钟的测试运行时不能打开。

## I2 常驻工具

`during` 和织入体里不能 `pay`、`fire`，所以应用的主循环写成一个工具，由宿主让它一直运行。

- **打开。** `xhost --keep-tool 编号.工具[=JSON]`，再加 `--serve`（一直服务到常驻工具都返回）或 `--serve-ms`。嵌入式宿主用 `x_agent::Resident::start`。
- **什么时候重新启动。** 线停下或换了版本，正在执行的调用会被取消，等线重新激活后用同样的参数再启动。跟着线走，换过多少次编号都不要紧。
- **什么时候结束。** 工具自己返回，或者线被拆出。
- **工具出错而线没停**，隔 100 毫秒再启动，连续出错时间隔加倍，最长 10 秒。一次运行超过 10 秒就重新从 100 毫秒算起。工具里的 `fail` 会让整根线进入故障，这时等线被换掉或重新织入。
- 重新启动是从头执行，做到一半的事要靠 `keep` 字段记住。预览工具不能常驻。
- 停止时先 `Resident::stop`，再拆出线，最后丢弃 `Resident`。直接丢弃会一直等到当前这次调用结束。

## I2 一直运行、听命令：`xhost --control`

给 IDE 用。应用一直开着，IDE 从标准输入发命令，从标准输出收回答和事件，都是**一行一个 JSON**，UTF-8。日志和出错的事写在标准错误，是看得懂的话。

```powershell
xhost --control --allow-net api.example.com:443 build/todo.Todo.xs build/todo.Web.xs --keep-tool 1.remind --serve
```

放行的选项照旧写在镜像前面。镜像后面只能写 `--keep-tool`、`--serve`、`--draft-ms`，别的都用命令。命令要有 `id`（数字或字符串），回答带着同一个 `id`：做成了是 `"ok"`，没做成是 `"error"`，内容是给人看的原因，进程不退出。`replace` 换好了但是数据没有保存时，另有 `"code":"not_saved"`，这时新版本已经在运行。程序要判断是哪种情况时认 `code`，不要认原因里的文字，它随时会改。

| 命令 | `ok` 的内容 |
|---|---|
| `{"id":1,"op":"tools"}` | `{"strands":[…]}`，同 `--tools-json` |
| `{"id":2,"op":"call","strand":"todo.Todo","tool":"add","args":{…}}` | 结果。预览工具另有 `"draft":草稿号`，`ok` 是草稿。`args` 没有参数时可以不写。加上 `"limit_ms":5000`，超过这么久就取消，撤销它的效应，回答 `error`。工具断线时 `error` 旁边另有 `"at":{"file":…,"line":…}`，见“Q2 断线说出在哪一行” |
| `{"id":3,"op":"approve","draft":1}`、`"discard"` | `null` |
| `{"id":4,"op":"replace","images":["路径",…]}` | `null`。按线的全名对应，要么都换要么都不换；原来没有的线就织入，没写到的线不动 |
| `{"id":5,"op":"allow","strand":…,"key":…,"folder":"文件夹","write":true}` | `null`。把文件夹放行给这个依赖，没写 `write` 就只能读，见“T5 放行文件夹” |
| `{"id":5,"op":"allow","strand":…,"key":…,"program":"程序"}` | `null`。放行一个程序，见“T5 放行程序”。两种都可以加 `"early":true`，见“提前放行” |
| `{"id":6,"op":"disallow","strand":…,"key":…}` | `null`。收回，没有放行过也算做成 |
| `{"id":5,"op":"allow","strand":…,"insert":"目录"}`、`"disallow"` | `null`。这根线能不能插入这个目录里的镜像，见“K2 装插件”。`allow` 时没有这根线是错误，除非加上 `"early":true` |
| `{"id":5,"op":"answer","request":1,"allow":true}` | `null`。答复下面的 `approval` |
| `{"id":6,"op":"stop"}` | `null`。拆出全部的线以后才回答，随后退出。关闭标准输入也一样 |
| `{"id":7,"op":"save"}` | `null`。把 `keep` 存好才回答，要写 `--state`，见下一节。加上 `"to":"目录"` 时另外写一份到那个空目录里 |

| 事件 | 什么时候 |
|---|---|
| `{"event":"ready"}` | 每根线都激活了，或者确定起不来（前面有 `fault`）。最多等 `--wait-ms`，默认 10 秒 |
| `{"event":"active","strand":…}` | 激活了，或者从故障里恢复 |
| `{"event":"fault","strand":…,"reason":…}` | 断线、没能激活、缺依赖、不能用 key、监听不了、常驻工具出错。`strand` 是 `null` 时表示启动失败，随后退出。断线并且知道位置时另有 `"at":{"file":…,"line":…}`。缺依赖时另有 `"code":"missing_dependency"`，`--state` 里的数据和这个版本的 `keep` 接不上时另有 `"code":"saved_data"` |
| `{"event":"listening","strand":…,"address":"127.0.0.1:8080","declared":…}` | 开始监听，要写 `--serve`。`declared` 是 `x.pack` 里的地址。监听全部网卡时 `address` 给本机能打开的地址 |
| `{"event":"approval","request":1,"by":…,"strands":[{"strand":…,"adds":[…]}]}` | 主控线要换上权限更多的版本，或者要插入一根要权限的线，等 `answer`。`by` 是主控线，`adds` 是多要的权限，新插入的那一项另有 `"insert":true` |
| `{"event":"returned","strand":…,"tool":…,"value":…}` | 常驻工具自己返回了，不再启动 |

- 由别的线插入的线也在 `tools` 里，也能 `call`，也有 `active`、`fault`，拆出以后就没有了。
- **谁先做完谁先回答**，慢的调用不挡别的命令。要按顺序就等前一个的回答再发。
- 线正在激活或者换版本时，`call` 等它，最多等 `--wait-ms`；确定起不来就马上报错。
- `replace` 等新版本激活才回答，30 秒没有激活就退回旧版本。换之前先等旧版本手里的调用取消、HTTP 请求做完。
- `stop` 最多等 5 秒。工具里有死循环也停得下来；撤销的代码里有死循环时停不下来，回答 `error`，强行结束，退出码 1。
- `--listen 原地址=127.0.0.1:0` 由系统挑一个空的端口，实际端口在 `listening` 里。
- `--control` 不记 `replace` 换上的版本，下次启动用哪个镜像由启动它的程序决定。数据用 `--state` 留着，见下一节。
- 嵌入式宿主可以直接用 `Runtime::update`（按名字换，等到结果）、`Runtime::health`（线能不能用、为什么不能）、`Runtime::listen`（给后来才激活的线补上监听）。

## F20 命令行程序：`xhost --start`

一根线的一个工具就是程序的开头，标准输入输出都归它。写法和退出码见 [`spec/run.md`](../spec/run.md) 第 3 节，平常用 `x run 目录 -- 参数` 就行，它会替你写好下面这一行：

```powershell
xhost --allow-console count.Main.term build/count.Main.xs --start 1.main -- 文件.txt --quiet
```

- **`--start` 放在最后，** 前面只能有镜像，`--` 后面原样交给程序。不能和 `--control`、`--virtual-time` 合用。不需要 `.tools.json`。
- **开始以前**等每根线都激活，或者确定起不来，最多等 `--wait-ms`，默认 10 秒。起不来时退出码是 1，缺依赖的话会写出要加的选项。
- **宿主的话只写标准错误：** 线的日志、断线的原因、监听的地址。线声明了 `listen` 时自动开始监听，不用写 `--serve`。
- **没有人可以问。** 换线、插线要更多权限的，一律当作不同意。
- **停下。** 程序返回、断线、读标准输出的一方走了、按 Ctrl-C（Linux 上还有 SIGTERM、SIGHUP），都先拆出全部的线、存好数据再退出。被信号叫停时退出码是 128 加信号编号，Ctrl-C 是 130。再按一次立即退出。拆出超过 5 秒就强行结束。

### `std.cli.Terminal@1` 和 `--allow-console`

`--allow-console 线全名.键` 把宿主自己的标准输入输出给这根线，依赖可以是 `std.cli.Terminal@1`，也可以是 `std.system.Console@1`。换了版本以后仍然有效。命令行里所有的放行共用一份缓冲，混着用两种接口时先写的先看到。

- 没有写 `--start` 时也能用，宿主的事件和线写的东西会交替出现。和 `--control` 不能合用，因为那时标准输入输出是命令通道。
- 读标准输入的线程一次只按请求读一段。等着读的调用被取消时，读到的内容留给下一次，不会丢。
- `Terminal` 的 `read_line` 和 `read` 在等新输入或等别的调用读完以前，先送出攒着的输出。缓冲里已有一整行或所需的字节、已知输入结束、调用 `read(0)` 时都不用等。写到终端仍然立即送出，写到文件或管道还会在攒满 64 KiB 或程序结束时送出。
- Windows 的终端里由宿主打开 ANSI 控制序列，退出时还原。
- 嵌入式宿主用 `Stdio::new` 建一份，再用 `Allow::Stdio` 放行给各根线。一个进程只建一份，退出前调用 `Stdio::finish` 和 `Stdio::restore`。

### 系统接口从哪里来

| 接口 | 命令行 |
|---|---|
| `std.system.Clock@1`、`std.system.Events@1` | 直接就有。没有时区表，`zone` 返回 `not_found`。虚拟时钟下没有 |
| `std.os.Environment@1` | `--allow-env 线.键=名字,名字`。值在启动时取一次。没有列出来的变量返回 `permission_denied`，目录和版本也是 |
| `std.os.Files@1`、`std.os.Directory@1` | `--allow-read`、`--allow-write`。能放进回收站，不能彻底删除、建链接、改权限 |
| `std.os.Changes@1` | `--allow-read` |
| `std.os.Sessions@1` | `--allow-program`。可以发信号，不能给子进程设环境变量 |

`--state` 的目录、`--versions` 的文件和名字以点开头的，对这些接口也不开放。别的线提供了同名的键时用那根线。嵌入式宿主用 `Allow::Place`、`Allow::Tool`、`Allow::Environment` 和 `Runtime::provide_basics`；原来的 `Allow::Folder`、`Allow::Program` 仍然只给文件夹和程序接口，不会因为升级而多给权限。

## F21 程序文件

程序文件把 `xhost`、镜像、工具说明、启动选项和入口工具装在一起。只需把这一个文件复制到同一系统的另一台电脑。文件格式见 [runtime/seal/src/lib.rs 开头](seal/src/lib.rs)。

启动时从内存织入镜像，不解到临时目录。程序拿到全部参数，包括 `--help`、`--version`、`key` 和 `--`。标准输入输出、退出码、Ctrl-C 和退出时的拆出都和 `xhost --start` 一样。宿主的错误用实际文件名开头，去掉末尾的 `.exe`。缺少授权要重新制作程序文件，运行时加选项无效。

清单中可以写 `--allow-net`、`--allow-key`、`--allow-read`、`--allow-write`、`--allow-program`、`--allow-console`、`--allow-env`、`--key-group`、`--listen`、`--state`、`--wait-ms`、`--stack`、`--memory`。每个选项带一个值。

`--allow-read`、`--allow-write`、`--allow-program` 在等号后面的路径，以及 `--state` 的值，可以用两个记号开头。记号后面要么没有内容，要么以 `/` 或 `\` 开头。

- `{exe}` 指程序文件所在的目录。例如 `--allow-read pick.Main.files={exe}/data` 总是读程序旁边的 data 目录。
- `{data}` 指当前用户的数据目录下以清单里的包名命名的目录，用到时自动创建。Windows 在 `%LOCALAPPDATA%` 下，Linux 在 `$XDG_DATA_HOME` 下，没设时用 `$HOME/.local/share`。例如 `--state {data}` 让改过文件名的程序仍能接着用原来的数据。
- 其他相对路径从启动程序时的当前目录算。

宿主读不到自己的文件或尾部，或者没有程序标记时，按普通 `xhost` 启动。读到标记后如果发现损坏，会提示换一份程序文件并以 2 退出。摘要只检查内容是否损坏，不证明来源。

## 081 内存什么时候放掉

依据 [spec/xir.md](../spec/xir.md) 7.1、12.7，[spec/concurrency.md](../spec/concurrency.md) 第 8 节。实现在 `core/src/runtime/v5/memory.rs`。

- 每次激活有一摞临时主人：最底下的是激活自己的，`host.owner_enter` 每进入一层循环加一个，`host.owner_next` 清空，`host.owner_leave` 拿掉。激活结束时宿主检查都已离开。
- `host.owner_undo` 建的主人跟着下一次登记进撤销账本，那一项执行完或者不要了就放掉。`host.act` 时，被调用方这次执行造的值也一起留在账本里。
- 线的内存换下来以后，等当时已经开始的激活都结束才回收。`host.fresh` 让一直不结束的激活重新登记一次。
- 开发版（debug）回收临时主人和线的内存时先填上 `0xDD`。读到放掉的内存时，结果会明显不对，不会碰巧读到旧内容。
- 以前编译的镜像不用重编也能用，只是内存还是老样子；重编一次才有上面的效果。

## I2 关掉再开，数据还在：`--state`

```powershell
xhost --control --state data build/todo.Todo.xs build/todo.Web.xs
```

`xhost` 把每根线的 `keep` 存在这个目录里，下次启动时接着用。平常运行和 `--control` 都能写，写在镜像前面；目录不存在就建立。不写时和以前一样，关掉就没有了。没有 `keep` 的线和 `xir 0.1` 的镜像不存。

**启动时**和换线的交接完全一样（[types.md](../spec/types.md) 9.5）：按线的全名和 `keep` 的名字找，结构相同就照搬，不同就用 `migrate`，新加的求初始值。所以关掉以后换成新镜像再启动，也接得上。

**什么时候存。** 工具调用成功以后很快就存，实测 0.3 秒左右已经在盘上；跨线调用、HTTP 请求、`during` 里的改动也存。没变就不写。另外，下面几个回答发出以前已经存好，没存好就回答 `error`：

- `save`；
- `replace`：盘上已经是新版本的结构。没存好时新版本照样换上了，`error` 里会写明；
- `stop` 和关闭标准输入（退出码 1 表示没存好）。

**存的是什么。** 和“现在换线会交接的”是同一份：出错的调用做到一半的不存，停下时存的是 `act` 撤销以后的值。有一处不同：运行中存的是当时的值，如果进程被强行结束，`act` 来不及撤销，它对 `keep` 的改动会留着。外界那边同样来不及撤销，两边还是一致的。

**读不出来、接不上时**不启动这根线，`fault` 写明是哪个 `keep`、哪里不同，文件不动：

| `reason` 的开头 | 意思 | 怎么办 |
|---|---|---|
| `cannot read the saved data …:` | 文件坏了，或者是更新的宿主写的 | 用备份的文件换掉它。确定不要了才删掉它 |
| `the saved data does not fit:` | 镜像和数据的结构不同，又没有 `migrate`；或者值超出新的范围 | 换上能接的镜像。用 `replace` 就行，不用重启 |

**进程被强行结束或者断电**，目录里总有一份完整的：先写到旁边（`….keep.new`）并落盘，再改名。一次要存几根线时，先全部写到旁边再一起改名。

**存不进去**（磁盘满了、没有权限）时应用照常运行，发一次 `fault` `cannot save the data of …: …`，每 2 秒再试。

**一个目录同时只能给一个 `xhost` 用**，第二个启动失败，提示 `… is in use by another host`。上一个刚回答完 `stop`、还没退出时，新的会等它最多 2 秒。锁是 `lock` 文件上的占用，不跟着文件走，复制出来的目录可以直接用。

**要一份副本**（试新版本、换之前留底）：发 `{"op":"save","to":"空目录"}`，得到的一定是完整的，可以马上给另一个 `xhost` 用。自己复制也行，先 `save`，再复制 `.keep` 文件，`lock` 和 `….keep.new` 不用复制；复制时又有调用的话，几根线之间可能差一次。Windows 上复制时会短暂挡住存盘，宿主会再试。

**文件**：一根线一个，`摘要前 8 位-线的全名.keep`。内容是一行 `x.keep 1`、摘要，然后是线名、类型表，以及每个 `keep` 的名字、类型、结构和值（值的写法同 [remote.md](../spec/remote.md) 第 4–6 节）。没有加密，和别的本地文件一样谁都能读，key 不要放进 `keep`。

**代价**：复制数据时占着线，编码和写文件在另一个线程上。十万笔账（8 MB）时每次调用平均多 0.6 毫秒，最慢的一次 0.09 秒；`save` 0.6 秒，启动时读回 0.6 秒。很大的数据不适合放在一个 `keep` 里，因为改一处就要整份重写。值最多嵌套 1 万层。长链表存盘时，每个结点占两层（记录和 `Option`），所以最多大约 5,000 个结点，更长的用列表。

**不能用的情况**：和 `--virtual-time` 一起写；几根线全名相同。嵌入式宿主在织入以前调用 `Runtime::save_to`，之后用 `save`、`save_copy`、`flush`，没存成是 `Event::Unsaved`。

## T5 放行文件夹

线写 `need photos: fs.Folder@1` 或 `need photos: system.Folder@1`，用户按键放行文件夹。两者共用放行、排队、工作目录、撤销和排空规则。宿主加载镜像时分别核验完整接口与布局，调用时按这根线在该键上声明的接口编解码。同一根线可在不同键上使用两种接口，换线后同一键也可切换接口。规定见 [`spec/fs.md`](../spec/fs.md)。

```powershell
xhost --allow-write album.Album.photos=D:\照片 album.Album.xs --call-json '1.count={}'
```

- **启动时放行**用 `--allow-read`、`--allow-write`，`std.os` 的文件接口也用它们，见 [F20](#系统接口从哪里来)。文件夹不存在时 `xhost` 不启动。线或者依赖的名字写错了照常启动，但是会说“放行的文件夹没有用上”（`--control` 时是 `fault` 事件），因为线换过版本以后可能不再要这个依赖。
- **运行中放行和收回**用控制命令 `allow`、`disallow`，嵌入式宿主用 `Runtime::allow`、`Runtime::disallow`。`allow` 等线激活好、`during` 进完才回答，最多等 `--wait-ms`。
- **收回时**停止接受普通操作，给撤销效应留出使用旧授权的时间。`disallow` 成功表示这一代已封口，登记的后台工作已结束。超时时不恢复授权，旧读写或程序可能仍在收尾。要在同名重新放行后继续确认旧代，嵌入式宿主可用 [Runtime::revoke_local 和 LocalDrain](OS1-resources.md)。
- 正在读时取消，马上放弃；正在写时取消，写完再停，写好的照常撤销。
- 一个文件夹最多同时做 8 件事，别的排队。读写在单独的线程上，不占执行 X 代码的线程。

**出不去。** 每次从放行的文件夹开始，一段一段地往里开，每一段都相对于上一段的句柄，遇到链接就停。所以检查完以后路径被别的程序换成链接，也读不到、写不到外面。

**写不留半份。** 先写在旁边的 `.x-进程号-序号.tmp`，刷到盘上再改名盖过去，原来的权限、隐藏和压缩等属性、建立时间照旧。写到一半进程被杀掉时会剩下这个临时文件，`list` 不列出，可以手工删。

**回收站。** Windows 上是系统的回收站，这个磁盘没有回收站（U 盘、网络位置）、用户关掉了它、东西比它还大时返回 `failed`，不会直接删掉。Linux 上按 FreeDesktop 的规定放。

**不给线看的**，除了名字以点开头的，还有 `--state` 的目录、`--versions` 的文件。别把放镜像的文件夹放行写：能改镜像就能运行任何代码。

下表的错误分支按 `fs.Folder@1` 列出。`system.Folder@1` 保留成功值和断线规则，失败时交付[结构化错误](files/README.md#x-调用)。

| 情况 | 结果 |
|---|---|
| 路径中间的一段是文件 | 读是 `missing`，要新建时是 `wrong_kind` |
| `make_folder` 的位置已经有文件 | `wrong_kind`；已经有文件夹是做成 |
| `write`、`append`、`rename` 的目标文件夹还没有 | 自动建好 |
| 移进自己里面 | `bad_path`，写的是 `to` |
| 只读的文件、系统不让读写的 | `denied` |
| 别的程序不让别人用的文件 | 等 0.4 秒，还不行就是 `busy` |
| 设备、管道 | `denied`，`list` 不列出 |
| 名字里有 `?` `*` `<` `>` `\|` `"`，名字太长 | Windows 上是 `bad_path`，Linux 上能用的照常用 |
| 磁盘上的名字不能写成这里的路径（以空格结尾等）、带“隐藏”和“系统”两个属性 | `list` 不列出 |
| 放行的根路径已打不开，或打开后解析到别处 | `failed`，写明是哪个文件夹。新接口仅在核实解析位置不同时给 `other("root_changed")`，打开失败保留实际原因 |
| `read` 的 `start`、`len` 是负数 | 断线，原因里写明是哪个依赖 |

两种接口都按放行时解析得到的路径重新打开根目录。若原目录搬走后在同一路径建了另一个普通目录，解析位置仍相同，后续调用会访问新目录。宿主不跟踪原目录的文件标识。

### 提前放行

新版本多了一个必需的 `Folder`、`Program` 依赖时，不先放行就换不上，可是旧版本又没有这个依赖。这时 `allow` 加 `"early":true`：先记下，换成有这个依赖的版本时生效。

- 只放宽“现在没有这根线、没有这个依赖”这一条。文件夹、程序不存在，或者依赖已经有了但是类型不对，照样报错。依赖已经有时马上生效，和不写一样。
- 换线失败、退回旧版本，记下的都还在。`disallow`，或者拆出这根线并且没有新版本替它，就删掉。
- 新版本里这个依赖是别的类型时，算没有放行：必需的换不上，`optional` 的缺着，多一个 `fault` 事件。

## T5 放行程序

线写 `need git: process.Program@1` 或 `need git: system.Program@1`，用户放行一个程序，线就能运行它。规定见 [`spec/fs.md`](../spec/fs.md) 第 5 节。

两种接口共用同一类程序授权，均可在获准的 `fs.Folder@1` 和 `system.Folder@1` 中运行。宿主按每次调用开始时的完整接口名和布局交付结果。`process.Program@1` 仍返回 Output 或 ProcessErr，`system.Program@1` 返回 ProcessOutput 或 ProcessFailure，分别报告真实退出状态、两路截断和失败时的启动情况。见[受管程序的内部结果](core/src/program.md)。

```powershell
xhost --allow-program tool.Tool.git="C:\Program Files\Git\cmd\git.exe" tool.Tool.xs --control
```

启动参数、`allow`、`disallow`、换版本时的规则和放行文件夹相同。

- **放行的是哪个程序。** 要写完整路径，不在 `PATH` 里找。Windows 上只收 `.exe`、`.com`；`.bat`、`.cmd` 不收，因为系统会把参数当成命令再解释一遍。Linux 上要有运行的权限，脚本也可以。路径是链接时照原样启动，不换成它指向的位置。
- **别把放程序的文件夹放行写**，否则线能换掉这个程序。
- **参数**原样交给程序。太长（Windows 上合起来约 3 万字）是 `failed`。
- **在哪里运行。** `folder` 要写成 `photos.place()` 那样的完整路径，并且在放行给这根线的某个文件夹里（只读的也行），否则是 `denied`。没写时新建一个空的临时文件夹，结束后连里面的东西一起删掉。
- **结束得干净。** 主程序结束时，它留在后台的程序也一起结束，然后才返回。到时限、调用被取消、收回放行、拆出线、宿主自己被强行结束时，都是整串结束。Linux 上自己另开会话的程序（`setsid`，常见于后台服务）不在内，会继续运行。
- **时限**从启动时算起，是 0 或者负数时不启动，直接返回 `timeout`；超过一小时按一小时。
- **输出**边运行边收，满 16 MiB 以后的丢掉，程序不会因此停住。
- **环境变量**照宿主的给（代理设置也在里面），名字里有 `KEY`、`TOKEN`、`SECRET`、`PASSWORD`、`PASSWD` 的去掉，不分大小写。标准输入没有内容时是空的，不会等键盘。
- **退出码。** Linux 上被信号结束的是 128 加信号编号。
- 一次放行最多同时运行 8 个，别的排队，排队的时间不算在时限里。每次运行用自己的线程，不占执行 X 代码的线程。

## I2 录音

`x_mic` 用系统默认的麦克风录音，得到语音识别服务通用的 WAV：16 kHz、单声道、16 位。

```rust
let recording = x_mic::start()?;
recording.level();                 // 0.0 到 1.0，按分贝换算，直接画出来
let wav = recording.finish()?;     // 丢掉 recording 就是不要了
```

- `finish` 或者丢掉以后，麦克风已经关上，线程已经结束，系统的录音指示随即熄灭。只有一种例外：录音途中麦克风被拔掉或者被别的程序独占，系统的调用可能十几秒不返回，这时最多等 1 秒，线程随后自己收尾。
- 最长 5 分钟，到时间自动关上麦克风，`finish` 返回录到的部分。
- 开始不了时返回一句能直接给用户看的原因：没有麦克风、系统设置里不允许（写明到哪里打开）、被别的程序占用。
- 途中没有声音数据送来时，`level` 半秒后变成 0，`finish` 返回断开以前的部分。
- 接了虚拟声卡的电脑，默认的“麦克风”可能是它，录到的是静音，要在系统的声音设置里改默认输入。
- 只做了 Windows。别的系统上能编译，`start` 返回“这个系统上还不能录音”。

## I2 运行命令

`x_shell` 运行一条命令，给 IDE 的智能体用。前台、后台是同一个类型：

```rust
if let Some(why) = x_shell::refuse(command) { … }     // 不让运行，原因给模型看
let warning = x_shell::warns(command);                // 会删文件之类，写进让用户同意的问题里
let job = x_shell::Job::start(command, folder)?;      // 马上返回
let code = job.wait(Duration::from_secs(30));         // Some(退出码)，还在运行是 None
let new = job.read();                                 // 上次读过以后的新输出
job.stop();                                           // 丢掉 job 也一样
```

**怎么运行。** Windows 用系统自带的 PowerShell 5.1（不读用户的配置，不弹窗口），别的系统用 `sh`。写命令的模型要知道的：

- PowerShell 5.1 没有 `&&` 和 `||`，写成 `a; if ($?) { b }`。
- 没有输入：`Read-Host`、等人确认的程序马上失败或者读到结尾。
- 读写文件默认用 UTF-8（`Set-Content`、`>` 写的带 BOM）。读系统代码页的旧文件写 `-Encoding Default`。
- 退出码看最后一句：成功是 0，失败时是程序的退出码，没有就是 1。
- `ipconfig`、`dir` 这类系统程序输出英文，因为中文版只有系统代码页的。

**输出**里标准输出和错误按先后混在一起。UTF-8 和系统代码页一行一行地认，混着也不乱。行尾的空格去掉，进度条只留最后的样子。没读的超过 3 万字时，留最前 1 万字和最后 2 万字，中间写明省略了多少，占的内存不会一直涨。

**停下。** `stop` 或者丢掉 `Job` 时，命令和它启动的所有程序都结束，返回时已经结束；用它的程序崩溃时，系统也会把它们结束。命令自己结束以后，它用 `Start-Process` 留在后台的程序还在，`read` 能接着读，丢掉 `Job` 才结束。管不到的：用管理员身份启动的、计划任务和服务启动的；Linux 上自己另开会话的（`setsid`）。

**环境变量**照用户的给，代理也在里面；名字里带 `KEY`、`TOKEN`、`SECRET`、`PASSWORD`、`PASSWD` 的不给。

**`refuse`** 守住“应用的代码只能用 X 写”。Windows 上用 PowerShell 自己的解析器看语法树，只看不运行，约 0.3 秒；`refuse` 和 `warns` 问同一条命令时只看一次。拒绝的有：

| | 例子 |
|---|---|
| 别的语言的解释器、编译器、包管理器、脚本 | `python3.12 a.py`、`cmd /c "cd ui & node a.js"`、`Start-Process python`、`.\a.bat` |
| 看不出运行什么程序 | `& $x.Path`。变量只赋过一次写明的文字时看得出：`$x = 'D:\x.exe'; & $x check` 可以 |
| 运行拼出来的代码 | `Invoke-Expression`、`Add-Type`、`[scriptblock]::Create`、`FromBase64String` |
| 再套一层 PowerShell | `powershell -Command …` |
| 写别的语言的源文件，包括下载、改名、复制成 | `'…' > a.py`、`Rename-Item a.txt a.js`。`ui/` 里的 JS 用 IDE 写文件的工具写 |
| 写法不对的命令（只有 Windows） | 说明第几行、哪里不对，不用等运行了才知道 |

按命令的位置认，`echo go`、`git log -- node.txt`、`Get-Content a.py` 都可以。它挡不住存心绕过的，所以每条命令还要用户同意。

**`warns`** 有九句，几样都有时返回最严重的：清空磁盘或者分区、关机重启、删除文件、改注册表、停掉别的程序、丢掉没提交的改动（`git reset --hard`）、安装或者卸载程序、改系统的设置、用管理员的身份运行。返回空不表示安全，不认识的程序会做什么看不出来。

## I2 看 PDF

`x_pdf` 给 IDE 的智能体看 PDF，用 Windows 自带的组件，别的系统上返回“这个系统上还不能看 PDF”：

```rust
let count = x_pdf::pages(file)?;
let text = x_pdf::text(file)?;             // 每一页的文字，一页一项
let png = x_pdf::draw(file, 3, 1200)?;     // 第 3 页，宽 1200 像素
```

- **先看文字，再看图。** 看不了图的模型只能用文字。`text` 不分行，表格的每一格用空格隔开；扫描的图片、空白页是空的，这时才要画出来。
- 92 页的论文，取全部文字约 0.5 秒，画一页约 0.1 秒。宽和高最多 8000 像素，超过时一起缩小。
- 要密码才能打开的、坏了的、不是 PDF 的，各有一句原因。
- 阻塞，可以在任何线程上、同时在几个线程上用。返回以后不占着文件。
- 画图用软件画，不用显卡：系统自带的 `RenderToStreamAsync` 把显卡设备留到进程退出，有的显卡驱动会让进程退不出去。

## I2 膜的来去和等待

共享区由别的程序创建，它可能还没启动，也可能中途退出。宿主把它当作依赖的提供方（[xir.md 7.4](../spec/xir.md)）：

| 时刻 | 宿主做什么 |
|---|---|
| 不在 | 每 0.2 秒找一次。必需依赖的线停在 `Inactive`，`Runtime::missing` 写出在等哪块共享区；`optional` 的线照常激活 |
| 出现 | 检查每个字段都在范围内，再激活线或者进入 `during`。范围不对时这根线变成 `Failed`。织入时已经存在、范围不对，直接拒绝织入 |
| 创建者关闭 | 马上停用线或者退出 `during`，效应照常撤销，然后关闭共享区，好让创建者重新创建 |
| 创建者崩溃 | 同上，最多晚 1 秒 |

- **等字段变化。** `host.field_wait` 不占工作线程。每块共享区有一个系统线程看着，有变化就叫醒正在等的激活，由它们自己重新比较。不带等待格的写法会占着调用它的线程，每 50 毫秒看一次要不要取消。
- **存在但打不开。** 例如创建者用的是另一版 `x_membrane`。织入时就这样，拒绝织入；后来才这样，记一条 `x_runtime` 的日志，继续找。
- **谁来推进。** 来去和换线都要有人推进编排，也就是 `settle` 或者 `run_until`。宿主正在等一个工具的结果、并且已经等了 20 毫秒时，等结果的线程会顺便推进。应用的主循环写成一个一直不返回的工具时，创建者关闭了它也能停下来。
- **停用后重新激活**和接口依赖一样：`var` 重新求初始值，`keep` 保留。

## T4 宿主时钟

ABI v6 的 `host.now`、`host.mono` 分别返回 Unix 时间和单调时间的纳秒数。`Runtime::new()` 使用系统时钟。旧镜像里的两个原生时间函数仍可用。

`Runtime::for_test()` 只接收可信的 v6 镜像。每个实例有独立的就绪队列和计时器，从 2000-01-01 00:00:00 UTC 开始，单调时间从零开始。先跑就绪任务，全部挂起后直接推进到最早的到期时间。等待、预算和草稿有效期读同一个时钟。未绑定的膜会被拒绝。该模式用于调试调度和时间，不提供操作系统级隔离。

在仓库根目录运行以下示例。两个并发提醒分别在第 15 分钟和第 60 分钟到期，工具返回 `946688400000`。其中 `--wait-ms` 是宿主在现实中等待激活的上限。省略 `--virtual-time` 会按实际时间等待。

```powershell
cargo build --offline -p x -p xhost
target/debug/x build runtime/host/demo/clock.x --out target/clock
target/debug/xhost --virtual-time --wait-ms 1000 target/clock/clock.Reminder.xs --call 1.now
```

## N1 网络声明和正文解码

已织入时，嵌入式宿主可用 `Runtime::revoke_net()` 永久收回本实例内置 Http、Live、Socket 的全部出站许可，再用 `Runtime::wait_net_revoked(wait)` 等待排空。超时后权限仍已收回，可传 `Duration::ZERO` 复核。见[资源归属和排空边界](OS1-resources.md)。

v6 镜像的 NET 行将主机模式保存在 key，LISTEN 行将地址保存在 key、提供方的键保存在 value。加载时重新校验后，可以从 `Runtime::image_info` 读取 `nets` 和 `listens`。

[正文读取示例](host/demo/utf8.x) 直接从工具参数接收 Base64 编码的字节。运行 `x build runtime/host/demo/utf8.x --out target/utf8` 后，在 PowerShell 里执行以下命令。第一项返回“你好”，第二项返回“a�b”。

```powershell
xhost target/utf8/utf8.Reader.xs --call-json '1.decode={"body":"5L2g5aW9"}' --call-json '1.preview_text={"body":"Yf9i"}'
```

## N1 HTTP

宿主直接读取标准接口的 Request、写入 Response。接口字段和网络类型与 `runtime/core/src/runtime/v5/net/layout.xir` 核对。每次调用先复制请求，按当前调用实例的授权访问网络，把结果分配在调用方临时主人下。普通提供方优先，只有缺少提供方时才使用内置客户端。虚拟宿主要求先提供假的 Http。

- `xhost --allow-net api.example.com:443 Weather.xs …` 在镜像的 net 行以内放行。可重复指定，默认没有权限。嵌入式宿主在织入前调用 `Runtime::allow_net`。GET、HEAD 至多跟随五次，每一跳都重新授权。域名不分大小写，IP 地址按原文匹配，相对重定向沿用上一跳的主机写法。send 不跟随。系统 TLS 信任库，不读取代理配置。
- `xhost --listen :8080=127.0.0.1:18080 Api.xs --serve-ms 60000` 启动镜像已声明的监听，服务一分钟后继续处理余下的命令。未指定覆盖时使用镜像声明的地址。嵌入式宿主在激活后调用 `Arc<Runtime>::start_http`，传入地址覆盖表。启动后同址换线保留 HTTP/1.1 连接，拆出时关闭监听。换到新地址时需再启动相应监听。
- Tokio 驱动网络事件，X 调用仍走原有激活队列。每地址最多同时接纳 1024 个请求，满时回 503。第一版入站正文上限 16 MiB，超出时回 413，出站回答正文上限 16 MiB。

## N2 远程接口

部署示例、TLS 配置、握手、限额及换线规则见 [传输协议](remote/README.md)。v6 镜像沿用类型表字段，附带标为 remote 的接口声明，不改变本机接口 ABI。宿主按本端类型表逐项读写，解码后的数据由本次调用的临时主人持有。远程代理由宿主安装，不加载本机镜像，拆出时的 Removed.unmapped 为 None。

## T4 单元测试宿主

构建 `cargo build -p x -p xtest`，然后运行 `target/debug/x test spec/examples/geometry --json`。x 和 xtest 放在同一目录。每个测试运行一个子进程，父进程负责真实超时。xtest 只加载受信任的编译器产物，离线策略约束 X 宿主能力，不隔离任意机器码。

独立调试时，`x lower --tests <包目录> --out <目录>` 生成测试单元。用 xir-build 链接对应 .xs，并在同一目录准备被测线、测试文件内的假提供方和有工具的线的 .tools.json。运行 `xtest <目录>/模块.tests.xs --images <目录> --test 0`。序号从 0 起，最后一行是 JSON，通过、失败、命令行错误的退出码分别是 0、1、2。普通 xhost 拒绝测试镜像。

测试入口和被测线使用独立的装配表，共享该次测试的虚拟时钟。测试按全名装配，使用工具前核对签名与输入限制，接口调用走实例的调用队列。直接调用 act 时保留参数和返回值，并在移除提供方前逆序执行 backward。结束时先撤销剩余操作，按相反顺序拆出线，检查草稿、映射和主人内存。

返回 `Preview[T]` 的工具在测试里分两步：先出草稿，再像用户同意了那样提交，走的是和正式宿主一样的 `draft`、`apply`。草稿的值分配在测试自己的临时主人名下，提交以后、拆出以后都还能读。一份草稿最多提交一次；提交过、出草稿的线拆出或者停过，再提交得到“作废”，不会执行。没有提交的草稿在拆出线或者测试结束时放弃，不算残留。
