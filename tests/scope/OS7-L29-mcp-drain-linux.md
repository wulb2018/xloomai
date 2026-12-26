# [A] OS7 L29 MCP 回收凭据（207）

仅 Windows、WSL 的自建临时子程序和回环 HTTP。使用独立输出目录与合成工具，禁止访问真实 MCP、外部主机或用户数据。接口见 [CHECKED.md](../../runtime/mcp/CHECKED.md)。

| 观察点 | 验收 |
|---|---|
| 正常退出 | 主程序读到 EOF 自行退出，或答复后先于 stop 自行退出。取回真实退出码，非零码与被终止均可回收。 |
| 在途撤销 | 实收 tools/call 后每 50 ms 留一次活动计数。另线程 abort_and_reap，调用线程单独 join。记录调用次数、回收时间、最后一次活动。阻塞者短等 Pending，随后重等到 Reaped。终态后 350 ms 和 3350 ms 计数不得增长。 |
| 提前关 stdout | 子程序关闭 stdout 后继续活动。不能凭 EOF、is_running、调用返回或发出终止就确认退出。 |
| 受管树 | 子程序另起继承管道的受管后代，主程序先退出。须等受管组空和三个管道线程结束。Windows 仅看本 Job，Linux 仅看原进程组。 |
| 并发与重复 | 多线程同时等同一凭据，重复 stop、abort、stop_and_wait、零时限查询与释放 Server 后再等。终态必须一致，宽限期不重置，新连接不能复用旧凭据或被旧清理终止。 |
| 失败边界 | 以隔离测试替身模拟 wait 失败、受管组查询失败或清理超过观察上限，须为 Uncertain。HTTP 始终 Uncertain，不能据此宣称远端撤销或增加请求。 |

应用层还要复核 Book::drain 之前的 dispatch 等待。Pending 保留清理任务，Uncertain 保留未核实状态，不得把任一项显示成已结束。
