# OS0 资源基线与 OS1 首批连接

需求 120，2026-12-25。基线为 master `2ff501b`。以下路径从 runtime/ 起算。Windows x86_64 和 Linux x86_64 共用下面的 Rust 调度与网络实现。Linux 的实跑环境是 WSL，未在独立 Linux 机器验收。

## OS0 所有者和释放位置

| 对象 | 放行和所有者 | 取消、换线与回收 | 尚缺什么 |
| --- | --- | --- | --- |
| C11、C17 出站 HTTP、Live、Socket | core/src/runtime/v5/net/mod.rs 的 granted 和 Allowed::admit 取宿主与镜像权限交集。secret.rs 按请求填入获准的 key。短请求随调用，长连接由打开它的调用持有，同一运行时同一 StrandId 可以使用 | steps.rs 的 Stop 传播取消，resources.rs 的 Scope 随调用析构。live.rs 停止 dial::Job，socket.rs 的 run 协调收发及有时限的道别。旧调用退出后不向新线移交连接 | 宿主网络上界在织入前设置，129 增加整实例撤销，不能单独收回某个域名。换 key 不会收回已经发出的数据 |
| C11 入站 HTTP | net/gateway.rs 的 Gateway 属于宿主，按地址查当前提供线 | drain 等待处理中的请求，prune_listeners 清理无路由的监听。换线可保留端口 | 监听没有向 X 提供可转交的句柄 |
| C03、C12 文件夹和程序 | core/src/runtime/v5/allowed/mod.rs 的 Site 按线名和依赖放行，files/src/lib.rs 的 Folder 和 core/src/program.rs 的 Program 执行请求 | disallow 先标 leaving，再撤销绑定，等许可归还并关闭信号量。超时会报错。core/src/child.rs 的 Stop 保护启动和取消，win.rs 用 Job Object，linux.rs 用进程组 | 同用户进程仍有系统权限。现有一次调用没有长驻进程会话、独立的两路 EOF 和跨版本恢复 |
| C30 激活和等待 | core/src/runtime/v5.rs 的 Call 持有临时数据和 Lines。execution/src/queue.rs 管理执行权 | v5/steps.rs 恢复时复核等待格、取消和 Receipt。runtime.rs 的退役和 runtime/swap.rs 的替换使用线实例号。旧编号查当前线的映射不用于查连接 | 没有通用回调跳板、应用级资源预算、跨进程资源恢复 |

## OS1 连接引用

模块路径 v5 同时容纳两个 ABI 的代码。宿主网络入口仍要求 v6 和非虚拟时钟。v5 不增加入口，v6 的等待格、LiveId 和 SocketId 的布局不变。普通 X 的线字段仍只由取得执行权的激活访问。

### 138 通用宿主资源表

[resources.rs](core/src/runtime/resources.rs) 只在运行时内部使用。[网络接入](core/src/runtime/v5/net/line.rs) 让 Live 和 Socket 共用一张 `Table<Connection>`，同一实例同一线至多占用 64 个名额。短 Http 仍随单次请求结束。文件、进程和事件源尚未迁移。

| 环节 | 核验与回收 |
| --- | --- |
| 身份与类型 | 每项用弱引用标识 Runtime 的 Inner，保留分配身份。按实际 StrandId 查找，换线、回滚后不沿旧编号追到当前版本。用完整 Key 在表锁内取到稳定的 Arc，再在锁外检查提供方种类与关停标志。只有调用方获准的操作才能用编号。 |
| 预留和发布 | reserve 先计配额，未发布的 Reservation 在失败或取消时自动归还。发布前后检查许可和停止信号。revoke 标记已预留与已发布项，锁外发起关闭。撤销扫描之后才预留的旧请求也必须通过发布复核。 |
| 完成和终态 | finish 只归还配额，重复 next 仍可观察 EOF。每次调用的 Scope 在持有数量达到配额两倍时，下一次发布会移走一个已不占名额的旧对象。淘汰后在锁外关闭。异步 on_finish 通知只持表与完整代号，迟到也不能修改复用后的槽。 |
| 关停和析构 | close 原子拒绝新操作，归还名额、解除打开方持有并通知提供方一次。作用域退出也发起关停。在途操作持有 Arc，最后一个引用退出时先析构提供方对象，再归还槽。低 32 位槽号在所有表间分配，高 31 位代号在原表内递增，用尽即退役。 |
| 等待交付 | 读取或打开后，Receipt 持有尚未交付的内容。等待格恢复前取消会还回数据或关闭新连接。成功打开不算消费了数据，不改变 pay 和并行分支对已读数据的处理。 |

### 新提供方的最小接入步骤

1. 以一个稳定的种类枚举实现 `Managed::kind`，用 `Managed::stop` 发起关停。为共享配额的对象声明一张静态 `Table::new(limit)`，每个调用建立一个 `Arc<Scope<T>>`，只在同一所有者的分支中共享。
2. 先登记授权并调用 `reserve(&vm.inner, vm.id)`。需要异步完成通知时取 `reservation.on_finish()`。打开成功后调用 `reservation.publish(&scope, value, still_allowed)`。复核函数可以被调用两次，必须无副作用。只在成功时交付 `handle.id()`。提供方负责在结果写入失败或未交付时关闭对象。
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

验收入口见 [OS1 测试范围](../tests/scope/OS1-codex.md)。
