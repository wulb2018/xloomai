# OS0 资源基线与 OS1 首批连接

需求 120，2026-12-25。基线为 master `2ff501b`。以下路径从 runtime/ 起算。Windows x86_64 和 Linux x86_64 共用下面的 Rust 调度与网络实现。Linux 的实跑环境是 WSL，未在独立 Linux 机器验收。

## OS0 所有者和释放位置

| 对象 | 放行和所有者 | 取消、换线与回收 | 尚缺什么 |
| --- | --- | --- | --- |
| C11、C17 出站 HTTP、Live、Socket | core/src/runtime/v5/net/mod.rs 的 granted 和 Allowed::admit 取宿主与镜像权限交集。secret.rs 按请求填入获准的 key。短请求随调用，长连接由打开它的调用持有，同一运行时同一 StrandId 可以使用 | steps.rs 的 Stop 传播取消，net/line.rs 的 Opened 随调用析构。live.rs 停止 dial::Job，socket.rs 的 run 协调收发及有时限的道别。旧调用退出后不向新线移交连接 | 宿主网络上界在织入前设置，尚无在线撤销授权代。换 key 不会收回已经发出的数据 |
| C11 入站 HTTP | net/gateway.rs 的 Gateway 属于宿主，按地址查当前提供线 | drain 等待处理中的请求，prune_listeners 清理无路由的监听。换线可保留端口 | 监听没有向 X 提供可转交的句柄 |
| C03、C12 文件夹和程序 | core/src/runtime/v5/allowed/mod.rs 的 Site 按线名和依赖放行，files/src/lib.rs 的 Folder 和 core/src/program.rs 的 Program 执行请求 | disallow 先标 leaving，再撤销绑定，等许可归还并关闭信号量。超时会报错。core/src/child.rs 的 Stop 保护启动和取消，win.rs 用 Job Object，linux.rs 用进程组 | 同用户进程仍有系统权限。现有一次调用没有长驻进程会话、独立的两路 EOF 和跨版本恢复 |
| C30 激活和等待 | core/src/runtime/v5.rs 的 Call 持有临时数据和 Lines。execution/src/queue.rs 管理执行权 | v5/steps.rs 恢复时复核等待格、取消和 Receipt。runtime.rs 的退役和 runtime/swap.rs 的替换使用线实例号。旧编号查当前线的映射不用于查连接 | 没有通用回调跳板、应用级资源预算、跨进程资源恢复 |

## OS1 连接引用

模块路径 v5 同时容纳两个 ABI 的代码。宿主网络入口仍要求 v6 和非虚拟时钟。v5 不增加入口，v6 的等待格、LiveId 和 SocketId 的布局不变。普通 X 的线字段仍只由取得执行权的激活访问。

1. Seat 在联网前占位，同一所有者至多 64 个未结束连接，打开失败时随栈归还。Key 的低 32 位是槽，高 31 位是代，首代从零开始。最后一个引用释放后槽才能再次分配，代耗尽就退役。表只记录弱引用。编号可猜，权限由所有者、接口种类和存活状态一起决定。
2. 读、发和关都经 Resource 区分 Live 和 Socket。查表时固定 Arc，检查关停标志后才接收操作。表锁不跨等待，不在表锁内释放最后一个强引用。不同调用同时关闭时只有第一次交换标志的调用通知提供方，并从打开者清单移除连接。
3. 已进入的请求持有旧对象。读完成后再看关停标志，关停先到就返回 closed。已确定的结果仍由等待格交付一次，恢复前取消时 Receipt 把数据还给原读取状态。已经交给系统的发送不会重新发送。后台网络任务独立持有自己的缓冲，迟到的 vacate 只能按完整 Key 归还旧名额。
4. EOF 释放连接配额，保留最近的终态供重复 next。显式 close、调用结束或撤权使这些编号失效。连接配额、表槽、后台任务的实际析构时间各自独立。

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
