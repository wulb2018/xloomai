# OS0 资源基线与 OS1 首批连接

需求 120，2026-12-25。基线为 master `2ff501b`。以下路径从 runtime/ 起算。Windows x86_64 和 Linux x86_64 共用下面的 Rust 调度与网络实现。Linux 的实跑环境是 WSL，未在独立 Linux 机器验收。

## OS0 所有者和释放位置

| 对象 | 放行和所有者 | 取消、换线与回收 | 尚缺什么 |
| --- | --- | --- | --- |
| C11、C17 出站 HTTP、Live、Socket | core/src/runtime/v5/net/mod.rs 的 granted 和 Allowed::admit 取宿主与镜像权限交集。secret.rs 按请求填入获准的 key。短请求随调用，长连接由打开它的调用持有，同一运行时同一 StrandId 可以使用 | steps.rs 的 Stop 传播取消，resources.rs 的 Scope 随调用析构。live.rs 停止 dial::Job，socket.rs 的 run 协调收发及有时限的道别。旧调用退出后不向新线移交连接 | 宿主网络上界在织入前设置，129 增加整实例撤销，不能单独收回某个域名。换 key 不会收回已经发出的数据 |
| C11 入站 HTTP | net/gateway.rs 的 Gateway 属于宿主，按地址查当前提供线 | drain 等待处理中的请求，prune_listeners 清理无路由的监听。换线可保留端口 | 监听没有向 X 提供可转交的句柄 |
| C03、C12 文件夹和程序 | core/src/runtime/v5/allowed/mod.rs 的 Site 按线名和依赖放行，files/src/lib.rs 的 Folder 和 core/src/program.rs 的 Program 执行请求 | 144 按每次放行登记工作线程，见下文。core/src/child.rs 的 Stop 保护启动和取消，win.rs 用 Job Object，linux.rs 用进程组 | 同用户进程仍有系统权限。现有一次调用没有长驻进程会话、独立的两路 EOF 和跨版本恢复 |
| C30 激活和等待 | core/src/runtime/v5.rs 的 Call 持有临时数据和 Lines。execution/src/queue.rs 管理执行权 | v5/steps.rs 恢复时复核等待格、取消和 Receipt。runtime.rs 的退役和 runtime/swap.rs 的替换使用线实例号。旧编号查当前线的映射不用于查连接 | 没有通用回调跳板、应用级资源预算、跨进程资源恢复 |

## OS1 连接引用

模块路径 v5 同时容纳两个 ABI 的代码。宿主网络入口仍要求 v6 和非虚拟时钟。v5 不增加入口，v6 的等待格、LiveId 和 SocketId 的布局不变。普通 X 的线字段仍只由取得执行权的激活访问。

### 138 通用宿主资源表

[resources.rs](core/src/runtime/resources.rs) 只在运行时内部使用。[网络接入](core/src/runtime/v5/net/line.rs) 让 Live 和 Socket 共用一张 `Table<Connection>`，同一实例同一线至多占用 64 个名额。读取器使用独立表。短 Http 仍随单次请求结束。进程和事件源尚未迁移。

R05 将每代出站授权和本地放行分别作为 Parent。预留项和已发布对象都是该代的子项。封口、拒绝新预留、标记旧项在同一表锁内完成，锁外逐一停止。新父项的分配身份不同，即使目录相同也不能接管旧对象。多把独立放行共用按实例和线统计的限额。查找时在锁内比对实例、StrandId、镜像元数据的分配身份、父项和完整槽代，同时取得强引用。弱引用防止对象地址复用混淆旧代，无需保留整个运行时。

同一根线的其他调用仍可借用原调用持有的连接，见 [网络规范](../spec/net.md)。文件额外核对打开时的调用作用域。普通 X 提供方的自定义编号未进入内置表，X05 的静态检查不会代替提供方的运行时授权。多层原生对象的析构顺序随各提供方另验。

| 环节 | 核验与回收 |
| --- | --- |
| 身份与类型 | 每项用弱引用标识 Runtime 的 Inner，保留分配身份。按实际 StrandId 查找，换线、回滚后不沿旧编号追到当前版本。用完整 Key 在表锁内取到稳定的 Arc，再在锁外检查提供方种类与关停标志。只有调用方获准的操作才能用编号。 |
| 预留和发布 | reserve 先计配额，未发布的 Reservation 在失败或取消时自动归还。发布前后检查许可和停止信号。revoke 标记已预留与已发布项，锁外发起关闭。撤销扫描之后才预留的旧请求也必须通过发布复核。 |
| 完成和终态 | finish 只归还配额，重复 next 仍可观察 EOF。每次调用的 Scope 在持有数量达到配额两倍时，下一次发布会移走一个已不占名额的旧对象。淘汰后在锁外关闭。异步 on_finish 通知只持表与完整代号，迟到也不能修改复用后的槽。 |
| 关停和析构 | close 原子拒绝新操作，归还名额、解除打开方持有并通知提供方一次。作用域退出也发起关停。在途操作持有 Arc，最后一个引用退出时先析构提供方对象，再归还槽。低 32 位槽号在所有表间分配，高 31 位代号在原表内递增，用尽即退役。 |
| 等待交付 | 读取或打开后，Receipt 持有尚未交付的内容。等待格恢复前取消会还回数据或关闭新连接。成功打开不算消费了数据，不改变 pay 和并行分支对已读数据的处理。 |

### 新提供方的最小接入步骤

1. 以一个稳定的种类枚举实现 `Managed::kind`，用 `Managed::stop` 发起关停。为共享配额的对象声明一张静态 `Table::new(limit)`，每个调用建立一个 `Arc<Scope<T>>`，只在同一所有者的分支中共享。
2. 每代授权创建独立的 `Parent::new(&TABLE)`，先登记授权并调用 `parent.reserve(vm.resource_owner())`。需要异步完成通知时取 `reservation.on_finish()`。打开成功后调用 `reservation.publish(&scope, value, still_allowed)`。复核函数可以被调用两次，必须无副作用。只在成功时交付 `handle.id()`。提供方负责在结果写入失败或未交付时关闭对象。
3. 每次操作先复核权限，用 `find(&vm.inner, vm.id, kind, id)` 查找并持有返回的 Arc 直到操作结束。正常终态用 `finish()`，显式关闭用 `close()`。撤权先在提供方禁止新操作，再调用 `table.revoke(&runtime.inner)`。表不保存授权策略。
4. 表锁和作用域锁不跨等待或提供方回调。具备线程亲和性的对象由指定线程持有，表中只放能安全跨线程传递的代理。提供方负责排队、取消、缓冲保活、迟到结果丢弃、回调退出和排空确认。释放名额或槽不能替代确认。普通 X 不持有系统句柄。

## 129 内置客户端的出站撤权

嵌入式宿主在管理线程调用以下接口。每个 Runtime 只有一代出站授权。即使拆出全部线再织入，已撤销的实例也不能重新放行。需要重新配置时由宿主创建新实例，重新核对镜像和权限。

```rust,ignore
runtime.revoke_net();
let drained = runtime.wait_net_revoked(std::time::Duration::from_secs(2));
// 超时后可在稍晚的管理周期复核，不阻塞调度器。
let finished = drained || runtime.wait_net_revoked(std::time::Duration::ZERO);
```

- `revoke_net(&self)` 发起撤销，可重复调用。登记和撤销都持有这个实例的状态锁。撤销先把关停过程计入待完成工作，设置不可逆标志并清空放行列表，再在锁外唤醒等待者。按实例扫描连接表时只复制弱引用，离开表锁再关闭。刚建好的连接先登记再复核，避免漏过扫描。
- 未获登记的 Http、Live.open、Live.open_send 和 Socket.connect 返回 denied，旧编号的 next 和 send 返回 closed，close 仍可重复。已登记但尚未确定结果的请求被撤销时返回 closed。原有线取消和宿主故障仍走原通道。已经确定的结果可在稍后恢复执行时交付，已经交给系统的内容无法追回。
- 三条路径共用 dial.rs 的单次 HTTP/1.1 连接。短请求仍有总时限和 16 MiB 上限。复制的权限列表不能绕过撤销标志。获取 key 前后、每跳重定向、解析后、各连接尝试、发送和发布连接时复核。TLS 下层也在每次 TCP 写入前检查。检查通过的单次系统操作可能与撤销交错，排空覆盖这些操作。
- `wait_net_revoked(&self, wait: Duration) -> bool` 在未撤销或期限到达仍有工作时返回 false，超时不会恢复授权。true 表示关停扫描完成，已登记的请求及其解析、凭据读取、连接、收发任务和持有的 TCP 对象均已退出或释放。正在运行的系统解析、阻塞密钥读取可能晚于调用者返回。保持调度器运行，在管理线程复核。排空不等远端确认，也不等 X 消费已确定的结果。
- 只涉及本实例的内置出站客户端。虚拟时钟、普通 X 提供方、入站 Gateway、remote、外部进程、原生库不变。不新增事件、命令、镜像字段或 ABI。按域名单独撤权、在线增权和通用原生回调均不在本批范围。

## 144 文件夹和程序

管理线程可分开收回和等待。保留返回的 `LocalDrain` 就能跨同名再次放行复核旧授权。下面直接封口，生命周期由宿主照常推进。

```rust,ignore
use std::time::Duration;
let old = runtime.revoke_local("album.Album", "photos", Duration::ZERO);
let closed = old.is_closed();
let finished = old.wait(Duration::from_millis(200));
// 以后可以复查，不会收回新放行的 photos。
let drained = old.wait(Duration::ZERO);
```

- `revoke_local(strand, key, grace)` 在本实例内选取当前放行。普通新操作从收回开始即拒绝。非零宽限期内仍可撤销效应。同期调用加入先发起的收回，不延长也不截短其宽限期。没有当前放行时，凭据覆盖该键还在排空的旧代。没有工作时查询立即成功。
- `is_closed()` 为真表示连撤销效应也不能再开始操作。`wait(wait)` 只在封口且所有登记的工作都已退出时返回真。超时可以重试。凭据不持有 Runtime，不授予权限。已排空的条目在下一次放行或收回时清理。
- 并发上限仍由信号量控制。排队者拿到许可后必须再次登记。已开始的写入允许写完。读调用可以先取消，排空仍等阻塞工作退出。使用放行目录作工作目录的程序同时登记在该目录和程序下，直到受管进程清理结束。Linux 自行另开会话的进程仍在管理范围外。排空不等 X 消费结果或整个线完成拆出。
- 原 `disallow(strand, key, wait)` 共用一个宽限与排空预算。返回错误时不恢复权限。按键再次调用会选取当时的放行。并发替换遇到正在收回或已被别人替换的授权会报错。非零宽限会同步推进生命周期，已进入的编排步骤不能被时限抢占。需要独立限时等待时用上面的零宽限方式，并保持调度器运行。

## 183、R44、R01 只读文件读取器

[内置提供方](core/src/runtime/v5/allowed/readers.rs) 把 [x_files::Reader](files/README.md#只读文件读取器) 接入 [std.system.Readers@1](../spec/fs.md)。使用既有文件夹放行，读取器本身不授予写入或程序工作目录权限。没有新增控制协议。原始 x_files 库仍可独立使用。

1. 在 [allowed/files.rs](core/src/runtime/v5/allowed/files.rs) 一侧，从调用方实际绑定的 Site 取授权。复用保护路径、排队和 144 的登记。打开前在 138 的 Table 中 reserve，阻塞线程持有该代工作凭据，在表锁外打开文件。发布到 Scope 前后复核放行代与关闭状态。撤销、取消或发布失败时释放读取器和预留名额。
2. 提供方把 Reader 放在可串行访问的 Managed 对象中，登记其所属的放行代。每次按 Runtime 实例、实际 StrandId、提供方种类和完整 Key 查找，再复核原放行。新放行不能接管旧对象。路径、文件名或系统句柄数值都不能用作资源身份。
3. 撤权先关闭该代的新操作入口，按该代找出并关闭含空闲读取器在内的全部对象。不能用实例级 revoke 一并关闭其他放行。表锁和授权锁不跨 I/O 或等待。排队期间撤权时，出队后要复核。读到 EOF 后仍能定位或读到后续追加，不能据此归还配额。
4. 每个实例的每根线独享 64 个读取器名额，满额或同一对象已借出时返回 busy。作用域、授权键和授权代都须匹配。顺序读也使用显式偏移。借用一直持续到等待格恢复，交付时才更新位置。放弃结果只归还借用。已开始的系统读取仍可能执行。
5. ResourceSnapshot.readers 单独统计。空闲对象贡献一份 folders.work 登记，不占并发许可。读取期间再加一份线程登记。收回时先关闭对象并归还配额，在途文件可继续计入 closing。文件先于寿命登记析构，实际排空用 LocalDrain 确认。

## 153 按实例观察占用

嵌入式 Rust 宿主可用 `Runtime::resource_snapshot() -> ResourceSnapshot` 排查持续占用。示例在两个采样时刻比较名额与旧授权。

```rust,ignore
let before = runtime.resource_snapshot();
// 在管理线程下一轮观察时再次采样。
let now = runtime.resource_snapshot();
println!("连接配额占用 {} → {}，保留终态 {}，待释放 {}",
    before.connections.quota_used, now.connections.quota_used,
    now.connections.retained, now.connections.closing);
println!("出站登记 {}，排空中的文件夹 {}，程序 {}",
    now.outbound_pending, now.folders.draining, now.programs.draining);
```

### 连接与出站

`connections` 是当前实例所有线的 Live 和 Socket 表项合计。按运行时分配的弱引用身份匹配。下列四行互斥。

| ConnectionCounts 字段 | 计数单位 | 占配额 |
| --- | --- | --- |
| reserved | 已预留尚未发布的表项 | 通常占。Socket 可能在发布前收到结束通知，提前归还名额 |
| active | 已发布且仍记账的表项 | 占 |
| retained | 已发布并归还名额，保留终态供后续读取 | 不占 |
| closing | 已明确关闭、被淘汰、作用域退出或撤权标记后，尚未释放的表项，包含撤权中的预留 | 不占 |

`quota_used` 单独从记账位统计，等于 active 加仍记账的预留。上限 64 分别适用于每根线，实例合计可以大于 64。终态可能是正常 EOF 或失败，表里没有记录原因。表项释放和底层传输任务退出可以先后发生，不能从 closing 推算尚存的系统句柄数。

`outbound_pending` 统计内置出站登记，覆盖短 Http、Live、Socket。一次登记及其派生的解析、凭据或传输任务合计一次，到最后一个持有者退出才减一。短 Http 不占连接表。一个 Live 在等 next 时，可能同时有打开时保留的传输登记和 next 的登记。不要把登记数与连接表相加。`net_revoked` 表示停止接受新出站调用，`net_revoking` 表示撤权扫描仍在进行。扫描单独阻止排空，不计入请求量。

### 文件夹和程序

`folders` 与 `programs` 各返回一组 GrantCounts。`open`、`undo_only`、`draining` 依次统计开放、只接受撤销效应、封口后仍有后台工作的授权代数，三项互斥。包含提前放行。同名重新放行后，新代可与排空中的旧代同时出现。已排空但尚未清理的旧代不计入。

`work` 是这些授权下已登记的工作总量，排队尚未登记的不算。程序检查放行目录时也在该目录登记，选作工作目录后一直登记到程序结束。因此一个程序可同时贡献一份程序工作和一份文件夹工作。读取消后未退出的阻塞线程和收尾中的写入仍在其中。

### 一致性

结果只含数量和布尔状态。采样先复制本实例的授权登记状态引用，再逐个取样，出站状态与连接表各用自己的短锁。连接表内的计数来自同一次扫描，单个授权的阶段和工作量也一起读取。各授权之间、各组之间没有统一时刻，期间的放行、关闭或回收可能只在下一次采样出现。读取不清理表项、不持有连接或在途许可、不调用提供方、不等待排空。结果可长期保存。判定收回完成仍用 `wait_net_revoked` 或原来的 `LocalDrain::wait`。

验收入口见 [OS1 测试范围](../tests/scope/OS1-codex.md)。
