# 任务监督（R20）

## 授权和回执

可信宿主先认证调用方。每组 caller、supervisor、task 使用唯一的私有日志路径，
在服务内共享同一个 Arc<JobSupervisor>。JobPolicy 固定主体、监督域、任务名、
允许的程序、环境键、可选目录键及绝对路径、是否允许 supervised。程序及日志目录
由宿主保护，不能放在任务可替换的路径。参数和输出会以明文保存在日志中，
不要把凭据放入意图、输出或日志路径。日志校验只检测意外损坏。

首次显式调用 JobSupervisor::create。以后只用 recover，缺失、占用、损坏或配置
不符时核实原件，不在其它路径重建。Windows 独占打开，Linux 以 0600 新建并锁定。
Runtime::allow_supervisor 将此对象交给指定线的一个键。离线拒绝。传入工作目录时
还须有同键、同路径的 Folder 授权，或本代已绑定、同一目录的 Changes 授权。
后者用于工作目录助手，观察权本身不包含程序执行权。日志头保存目录身份，
恢复时核对原对象，登记和启动时另核对原路径。旧版有目录授权但缺少身份的日志
不能自动升级，须保留原件并核实已有操作。程序沿用 Sessions 的参数、环境和树约束。
后台模式需要 JobPolicy.supervised，不会自动安装系统服务。

每次 claim 比较完整意图，已确认操作仍去重。保留至多 1024 个登记、每项 16384 条
事件、每个意图 64 KiB、每个输出事件 64 KiB、整份日志 64 MiB。写入并同步记录，
再同步已提交尾位置。达到上限拒绝新任务，运行中无法继续可靠记录则停止并要求核实，
不能靠删历史重新启动。业务状态和游标由调用方先保存再确认。next 跳过已有历史上界
返回 history_gap。超时返回 none。heartbeat_age 是本机监督线程最近一次检查的年龄，
不追加进度。程序标准输入关闭，输出按通道连续记录，终态保留截断标志。

监督线程独立于发起调用。supervised 支持在原授权仍有效时由授权客户端重连。
前台受调用取消约束。stop 只控制匹配的当前登记。撤销监督或目录授权会停止相关进程，
排空包含进程回收和日志收尾。重新放行后等待实例激活再查询旧回执。
进程外重启只恢复日志，遗留 starting 或 running 转 uncertain，禁止按 PID 重新控制
或盲目启动。启动失败保留 ProcessFailure，目前待核实项需宿主介入。

## 系统服务和定时任务

service::ManagedUnit::existing 只接受本机已知的单个简单名称。默认只读，调用方
另行授权 with_control 才允许 Start 或 Stop。Windows 调用系统目录的 sc.exe 或
schtasks.exe，只支持根目录任务。Linux 通过 /usr/bin/systemctl 分开用户及系统
service 和 timer，传入不带后缀的名称。启动 timer 表示启用当次计时。
返回原始退出码、两路有界输出与截断标志。systemctl show 即使退出码为零也应
检查 LoadState。超时不自动重放。这里不注册、不提权、不更改启动项。
真实安装、重启、睡眠补跑和卸载需另外获准的环境，当前只测管理器查询。

## 常驻服务与前端分离

[supervise 示例](../agent/examples/supervise.rs)把 Runtime、JobSupervisor 和授权的生命周期绑定到可信代理。使用一个主体、一个程序及一份计划。启动参数来自宿主，代理必须先验证客户端，不能把管理管道交给模型或页面。以 [Archive](../../ide/recovery/archive.x) 为调用方，在仓库根目录执行以下命令，Windows 可在二进制名称后加 .exe。

```sh
cargo build --offline -p x_agent --example supervise
target/debug/x build ide/recovery --offline --locked --out target/r29jobs
target/debug/examples/supervise create HOME target/r29jobs/recovery.Archive.xs recovery.Archive client1 resident build PROGRAM
```

把 HOME 和 PROGRAM 替换成私有目录与受信任的可执行文件绝对路径。预建 HOME/work 和 HOME/receipts，程序不应能修改 receipts、镜像或 journal。按 [计划格式](../../ide/recovery/README.md) 在 receipts/intent.json 写入任务 build、唯一操作号、directory_key 为 work 的计划。示例不提供系统权限隔离。先审核整个命令和数据，再允许 begin。

代理保持标准输入输出管道常开，每行一个 JSON，请求及响应交替，单请求连换行上限 1 MiB。前端断开时代理继续持有管道，不关闭输入。服务退出后改用 recover 及完全相同的参数，不得重建日志。

```json
{"op":"call","tool":"prepare","args":{"windows":false}}
{"op":"heartbeat"}
{"op":"call","tool":"snapshot","args":{}}
{"op":"call","tool":"advance","args":{"windows":false}}
```

Windows 改传 true。首次明确启动用工具 begin，args.expected 取 prepare 的 ok.lease。重连先 prepare 再核对 snapshot，不把较新的监督序号写入本地游标。逐次 advance 并按完整 lease 与连续 sequence 补读，分别拼接 stdout 与 stderr 的 payload。等待时可重试查询。ready 之后核对完整回执和持久性，业务方持久去重后才用 confirm，args.expected 为 snapshot 的 ok.progress。重复确认不会产生新任务。review 必须人工核实，不自动补发。Windows 发布失败若 visible 为真也要保留证据，回读核对并另外确认目录持久性。

取消用 cancel 并传同一 lease。代理可独立发送 `{"op":"revoke","key":"work"}` 或把键改成 supervisor。closed 只代表封口，drained 才代表后台退出。恢复查询须重新认证和授权。代理关闭标准输入时服务主动撤权并等待排空。进程异常退出后仅用 recover 恢复日志。

### 保留调用方状态

将首参改为 `create-keep`，其余七个参数不变。它独占新建 HOME/journal 目录，在其中使用 jobs 监督日志和 keep 状态目录。恢复只用 `recover-keep`。普通模式的 HOME/journal 是单个文件，旧模式与新模式不能混用。不能对遗失的日志重新 create。不要将这些文件放入被监督任务能修改的路径。

启动时先绑定独占目录，再织入和等待激活。恢复走 Runtime::resume_from，每根从磁盘恢复的线都须有原始 keep。缺少目录、存档、日志、状态损坏、目录被占用或策略不符均不得作为首次运行。单独收到监督日志中的完成事件也不能证明业务已入账。

`{"op":"save"}` 在当前调用返回后执行 Runtime::save，等待成功返回 `{"saved":true}`。保存失败返回 broker_error 并结束代理。超时、管道断开或回执缺失都需要核对，不能推断未保存。使用支持业务通知的镜像时，route 后保存再启动，take_notice 后保存再交付，接收方按完整通知去重并持久入账，accept_notice 后再次保存。收到 review 时不自动重发。仅在核实归档持久性后 confirm。此模式不证明断电安全或防旧副本回滚。
