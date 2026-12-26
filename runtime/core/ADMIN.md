# std.admin 的受控视图

参见[服务查看器](../../spec/examples/service_monitor.x)和[合同第 32 节](../../spec/std.md)。真实来源由宿主固定，调用方只能读该视图、提交完整变更或按关联号请求报告。

- 通过 admin::View::new 传入作用域内正对象号、正账户号和一个 Backend。每个视图生成新的随机代。Runtime::allow_inspector、allow_maintenance 和 allow_diagnostics 分开绑定到线和键。每种许可只能安装一次，第一次使用时绑定到实例。复用已撤回的授权或替换对象须重建视图。账户号不是系统身份，不提供提权。
- Windows 的 SelfProcess 取当前进程，PrivateBytes 取其私有内存计数，ServiceStatus 保持指定本机服务的只读状态句柄。WindowsEdition 固定读取系统公开的 ProductName，返回 UTF-8 字节。FolderAttribute 保持指定目录的句柄，只公开归档位，写入须在打开目录时显式许可，变更时间冲突时停止。自带提供方不写注册表或修改服务权限。未能确认的限额返回 unknown。自定义 Backend 负责校验真实账户、原生权限、数据非敏感性和对象身份，服务版本切换必须使用受信启动器。
- startup_events 只计入 Windows System 日志中的 EventLog 6005 启动标记，最多取最近 128 个。不呈现消息正文。宿主可用 publish 追加经过过滤的活动和作用域内关联号。最多保留 1024 条，游标缺口报 history_gap。不得把正文、地址、用户标识或秘密塞进数值字段。
- 每个受信操作者使用独占、持久、私有的 Ledger 目录，不与应用共享写权限。Maintenance.approved 必须独立核对完整请求。先持久记录意图，再由后端按旧值和修订写入，独立回读成功才保存回执。同号不同请求拒绝。只有意图时先核查实际状态，不重发。重新放行后不向新代提供旧代回执。撤销必须引用同对象同代的已确认原始操作，新号、新修订，严格反转原值。
- Diagnostics 只把视图内匹配关联号的结构化事件序列化。至多暂存 64 份，每份上限 64 KiB，宿主用 take 取走。仅将随机编号交给 X。不读取进程地址空间，不写原始转储。

## Linux 宿主

- XdgMode::open 由宿主选择可信绝对路径，末级拒绝符号链接。固定目录句柄，只读低九位权限作为属性。目录删除或 ctime 改变后必须重新授权。ProcResident 只取自身 statm 驻留页数，按运行系统页大小换算。OnlineCpu 从 sysfs 读取在线 CPU，报告整机容量，不能用作进程可用配额。
- OwnCgroup::open 仅适用于标准挂载的非根 cgroup v2。读取自身组和可见父组的 memory.max、cpu.max、cpuset 和 pids.max，并与物理容量和宿主传入的 Ceilings 求交。宿主负责补充隐藏祖先、服务及容器的限制。默认未知，只有确认无额外限制时才传 Unlimited。CPU 向下取整到千分之一核，不足一个单位的正值记未知。pids.current 和 pids.max 使用内核任务口径，含线程。每次采样前后检查组归属与各层目录身份，迁组或对象替换后重新授权。不同指标不保证来自同一时刻。
- startup_events 在宿主创建快照时通过绝对路径的 timeout 和 journalctl 查询系统日志。仅取 PID 1 的单元启动成功标记，固定投影 MESSAGE_ID，至多 128 条。不传单元名、日志文本或系统游标。不提供 systemd 或命令失败时拒绝创建。Linux 内置视图均只读。
