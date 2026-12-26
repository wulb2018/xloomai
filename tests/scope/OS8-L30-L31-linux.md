# L30、L31 受控管理与虚拟串口

基线 926243f。A 独立复核。离线构建工作区后，Windows 执行
`python -B tools/os8/observe.py`，WSL 在 Linux 构建副本分别执行

```sh
systemd-run --scope --quiet --collect -p MemoryHigh=6G python3 -B tools/os8/observe.py
systemd-run --scope --quiet --collect -p MemoryHigh=6G -p CPUQuota=50% -p TasksMax=256 python3 -B tools/os8/observe.py
```

- 两端都只读取本进程的内存和进程数。临时模拟服务使用两个账户号，
  读、维护和报告各自授权。未批准请求不写，同号同内容两次只写一次，换内容拒绝。
  同对象另一个账户的代号、错误关联号、过小和超上限请求均拒绝。
  仅交付单条 74 字节报告，逐字段比对且只可领取一次，另一关联号和另一账户无数据混入。
- WSL 宿主提供 32 MiB、250 毫核、16 个任务上限，与当前组及可见祖先逐项核对。
  第一次 CPU 控制器文件不全，结果 unknown。第二次有限值 250，其余两项均为 33554432、16。
  只验 cgroup v2 临时作用域，未测试独立容器、实际服务账户、系统设置修改或迁组。
- 串口只读授权挡住写请求，未进入虚拟驱动。缺驱动返回 not_found，拒绝返回 permission_denied。
  已独占期间再次打开失败，释放后可重开。移除、同名重接、过期移除、休眠和唤醒后
  不沿用旧授权，清单为空。重新登记并放行后成功。共进入驱动 5 次，3 次成功均析构，撤权后资源归零。
  未访问物理设备，未验证真实系统后台唤醒。

## [A] L30 临时服务身份和容器

在支持 systemd、Bubblewrap 和 setpriv 的 WSL 构建副本执行
`python3 -B tools/os8/observe.py --isolated`。先在 DynamicUser 临时服务执行，
再在隔离网络、PID、IPC 和主机名的容器中以非特权 UID 65534 执行。仅只读映射
运行库、样本、在线 CPU 和 cgroup。容器工作目录与临时目录均为 tmpfs。

服务与容器分别配置 20% 和 15% CPU，实测 200 与 150 毫核，内存与任务上限均取
33554432 字节、16。需上层限额不低于上述值。两个身份均只有一次批准的模拟提交，
仅交付一个 74 字节报告。无持久账号，无系统设置写入。未覆盖在线迁组。
