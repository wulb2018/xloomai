# 工作目录助手宿主验证（R21）

2026-12-26，基线 acf5238。构建 `x build spec/examples/workspace_helper --offline --out target/helper`。
使用临时嵌入端、临时私有状态与真实工作目录。无目录或监督替身。
Windows 用原版 strict_tree。WSL 原版在 jobs.claim 明确返回 unsupported，
没有启动。下列 WSL 正向数据使用临时副本，仅把 strict_tree 显式改成 group。
不能据此声称 Linux 已经支持严格进程树。

## 复核步骤

- 先用 Runtime::save_to 指定私有状态目录。调用 allow_changes 绑定
  workspace_helper.Assistant 的 workspace 键，Root::directory 使用默认只读权限。
  独立 JobPolicy 选择固定程序、空环境键表、task 为 workspace、显式 supervised，
  directory 为同键同绝对路径。首次 create，随后 recover，allow_supervisor
  绑定 supervisor 键。每次换代后由宿主对新实例重新放行并等待激活。
- 子程序无参数，在工作目录追加一个字节作为独立计数，向两路输出 alpha 和 beta，
  100 ms 后退出 7。存在 slow 标志时改为等待 10 秒，留给撤权或主动停止。
  在首次 launch 前将原目录改名，原路径创建另一目录。两端均拒绝 claim，替代目录
  无副作用。恢复原目录，scan 只报告新增 a。
- launch(once) 后 poll，第一项 starting 未确认。保存后退出，另一进程重新打开
  状态与日志。resume 返回序号 5，poll 仍重投序号 1。逐项确认 1 至 5 后为空，
  两路各一项，退出码 7。再次 launch(once) 仍为第一代，计数为 1。另做一次
  运行中重新绑定 Tools、相同意图重试，保存后直接退出进程跳过析构，结果相同。
- 第三进程每轮 update 同一镜像，重新放行，运行 4 次 resume、3 次 poll、3 次
  launch(once)，另以 8 ms 执行时限取消一次空闲 scan。每轮检查无待处理操作且
  资源表各项全零，取走宿主事件。1000 轮后再以新操作号启动慢程序。撤回
  workspace 等待排空，重新放行后读到 revoked。确认完毕另起一项并调用 cancel，
  得到 requested。Windows 退出码 1，WSL 信号 9。总共三个操作号，最终计数 3。

## 实测

每端 1000 轮、10000 次混合调用、1000 次取消、取走 11003 个宿主事件。
压力阶段对原操作的新增启动为零。序号 1 的重投是未确认数据，未重复提交。

| 指标 | Windows | WSL（group） |
|---|---:|---:|
| 启动至绑定工具 ms | 17.77 | 14.68 |
| 总耗时 s | 36.63 | 41.80 |
| 每秒轮数 | 27.3 | 23.9 |
| 每轮 p50 / p95 / p99 ms | 38.33 / 49.02 / 49.83 | 43.57 / 47.75 / 51.46 |
| 最慢 ms | 59.08 | 51.98 |
| 进程累计 CPU s | 18.83 | 16.00 |
| 第 10 → 1000 轮 RSS MiB | 24.88 → 26.48 | 26.88 → 28.15 |
| 峰值 MiB | 27.12 | 28.15 |
| 第 10 → 1000 轮句柄或 fd | 122 → 123 | 11 → 11 |

WSL 线程 30 → 30，映射 234 → 236，第 500 轮起采样均为 236。
第一轮对照不取走事件，Windows RSS 24.84 → 28.71 MiB，句柄 122 → 122。
不能从有限采样证明内存长期有界。Windows 线程和映射未采样。
未做整机断电、跨机断网、满队列风暴和 Linux 原版严格隔离正向验收。
