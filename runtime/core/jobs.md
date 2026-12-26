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
还须有同键、同路径的 Folder 授权。程序沿用 Sessions 的参数、环境和树约束。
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
