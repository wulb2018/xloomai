# 受管程序的内部结果

[Program::run](program.rs) 在一次执行中返回 [Report](program/detail.rs)。[受管调用](runtime/v5/allowed/programs.rs) 的 run_detailed 还覆盖入队、选工作目录、创建工作线程、回收与取消交付。Report 仅供运行时内部使用。两种 X 合同共用原授权，不增加可直接启动程序的公共入口或控制命令。

## 两份结果各自的用途

- **兼容结果**由原 `std.process.Program@1` 消费。Output 含 code、两路内容与合并的 is_cut，Failure 可含程序路径、目录和系统消息。不要把它作为新的诊断信息。取消仍走原取消通道。
- **Detail** 只保存下列结构化事实。[std.system.Program@1](runtime/v5/allowed/system_program.rs) 成功时用实际终态、两路截断标志和原输出字节，失败时只用 Detail。无日志、历史或跨运行时缓存。不额外启动程序或事后补查路径。启动失败后原有的 is_file 检查只决定旧文案。
- **范围**从受管调用开始。放行程序时的 Program::open、place、镜像与地址故障、调用任务被直接丢弃后无法交付的结果都不在其中。任务丢弃仍触发原取消守卫。

## 结构化接口

加载时按完整合同核验主版本、成员和嵌套布局。调用开始时选定合同，等待期间不随授权或换线改变。取消走原通道，不补发结果。正常返回的进程即使退出值非零或被信号终止也交付成功分支。未观察到终态给 unknown。out_cut 和 err_cut 只反映已知的限额截断，不能据此推断已读到 EOF。

失败时交付 ProcessFailure。cause 固定使用 process.run 与 not_applicable。参数含零为 other("invalid_argument")，编解码超限为 too_large，目录未获准为 policy / permission_denied，时限为 timed_out。I/O 复用文件接口的错误分类和码域，未细分的为 other("io")。确认没有启动才给 outcome_known 为真。明确的参数、权限、时限与取消错误给 retry.no，其他给 unknown。不会自动重放。

| 内部证据 | X 可见值 |
| --- | --- |
| Arguments、Queue、Limit、创建工作线程失败 | phase.request |
| Directory、Temporary | phase.directory |
| Start、Adopt | phase.launch |
| Wait | phase.running |
| Finished 后结果编码超限 | phase.response，保留实际终态 |
| 工作线程失联 | phase.unknown、state.unknown、来源 unknown、原始码 not_recorded |
| started 明确为假或真 | state.not_started 或 state.started(status)。已启动但终态不可得时用 started(unknown) |

停止请求、回收等待的次要错误、读取量与管道错误留在内部。失败时不交付输出字节。

## 内部事实

| 字段 | 含义 |
| --- | --- |
| operation、stage | 操作固定为 `process.run`。内部阶段见下表 |
| failure | 保留原因、来源和原始码状态。可映射为 SystemErr。子进程非零退出和信号终止本身没有调用错误 |
| started | Some(true) 表示已取得子进程，可能尚未执行用户代码。Some(false) 表示未启动或 spawn 未返回子进程。工作线程失联且无证据时为 None |
| stop | 第一次向已管理的进程请求停止的原因。Timeout、Cancelled、AdoptFailed 和 WaitFailed 分开。没有请求时为空。不能由退出值推断 |
| cancelled | 交付已取消，可与已取得的退出状态或错误共存。取消发生在子进程退出之后时不伪造停止原因 |
| exit、wait_error | 只记录观察到的 Code(u32) 或 Unix Signal(i32)。未观察到就留空。超时或接管失败时，原有回收等待若失败，另外保存原因，不覆盖首个错误 |
| stdout、stderr | 每路单独记录保留字节数 kept、已观察到丢弃的 cut、读到 EOF 时的实际读取量 read、读失败原因 failure。未取到快照时该路为 None |

- 原始码保留 Win32、errno 或 Windows 恢复进程时的 NTSTATUS。域和 32 位值可无损转成 X 的字符串域与 I64。系统来源有实际码。库内检查、无原始码的标准库错误和策略拒绝为 Absent，失联的工作线程为 Unknown / Unrecorded。原因按枚举或 I/O ErrorKind 记录，不能由消息猜测。
- 旧接口将 Windows 退出码的位模式解释为 I32，将 Unix 信号映射为 128 加信号号。新接口分别给出无符号扩展到 I64 的退出码和 I32 信号。停止请求不能证明进程确实因此退出，观察到直接子进程终态也不能证明所有后代的状态。Linux 自行另开会话的进程仍不受原进程组管理。
- 兼容接口仍各保留最多 16 MiB，任一路截断即 is_cut。沿用原管道读取与等待预算。超时、等待失败时只尝试立即取得输出快照，未见 EOF 或计数溢出时 read 留空。received 计已成功读到的前缀，包含未保留字节。cut 为假只能说明快照时尚未见到截断。

### R42 标准输入的管道证据

非空输入的 stdin 快照保留 requested、confirmed 和实际观察到的 failure。按最多 4096 字节写入，confirmed 只计成功返回的字节数。尚无成功返回时留空。中断只重试未写入的部分，错误后不再写。空输入使用空设备，没有管道记录。快照不额外等待写线程，未观察到错误也可能尚未完成。程序可正常退出且未读完输入。不要用写入量推断消费量，或重放已经启动的程序。两个 Program 接口、process.run 的非字节进度与退出码规则不变。

双端用临时子进程实测 2 MiB 输入。不读即退出和读满 4096 字节退出时，Windows 本轮分别确认 69632、81920 字节，原始域 Win32、码 232。WSL 分别为 65536、73728 字节，errno 32。两者均观察到 BrokenPipe 与退出码 0。改为整块一次写入的前置对照中 Windows 返回 109，即使对方已读取前缀也没有成功返回的写入量。以上数值受缓冲和调度影响，不能用类别恢复系统码。完整读入时双端确认 2097152 字节，无管道错误。

## 阶段与来源

| 阶段 | 事实 |
| --- | --- |
| Arguments | 原参数编码失败按容量拒绝处理。NUL 参数为库内非法参数 |
| Queue | 取得运行名额前取消或授权已收回，尚未启动 |
| Worker | 创建专用线程失败取原始错误。发送方失联时启动和退出情况均未知 |
| Directory | 找不到可用的授权目录统一给 Policy / PermissionDenied，不透露候选目录存在性或底层错误。旧、新 Folder 都保留工作目录守卫 |
| Limit | 在现有目录检查之后，时限为零或负值时未启动便返回超时。先于 NUL 参数检查 |
| Temporary | 未指定工作目录时创建空目录失败。保留创建错误 |
| Start、Adopt | 启动前已取消、系统启动失败、已创建但接管失败分别记录。接管失败沿用原有终止和等待 |
| Wait | 启动后超时，或等待失败。前者保留原回收循环取得的状态，后者不补一次等待 |
| Finished | 原轮询观察到退出。取消交付时仍可有终态及管道记录 |
