# R45 独立进程恢复演练

工作树根执行 `python -B runtime/core/recovery/journal.py`，WSL 使用 python3。需要 Python 的 sqlite3 模块。这个独立工具只操作临时目录，不读真实 IDE 数据，不执行外部指令。生产宿主不依赖 Python。对照 [X45 的状态机](../../../ide/recovery/journal.x)。

- 每个现场分设主控、提供方、接收者三个 SQLite 文件，DELETE 日志和 FULL 同步。主控先保留操作号和完整内容，再确认内容就绪。只有刚将 content 条件更新为 dispatched 并成功提交的进程可执行一次。提供方写入一行代表一次外部效果，操作号没有唯一索引，便于观察错误重发。回执另行提交。
- 重启时 dispatched 只能查询提供方，既不依赖 PID，也不能由无回执推断未发生。操作号、内容、单次效果和回执须匹配。主控保存 committed 后才可交付。接收者按操作号唯一保存完整内容及回执，主控看到同一份记录才推进 sent、acknowledged。内容冲突返回 confirm。这里只模拟可信参与者和本地存储，不认证跨进程身份。
- 对 intent、content、dispatched、effect、receipt、committed、delivery、sent、acknowledged 九步，分别在 SQLite 写入后提交前、成功提交后让一次性工作进程立即退出（73）。父进程再用两个新进程先后恢复，检查最终物理行数及冲突输入前后状态。每个进程超时 15 秒。独立于 X 的内存模拟，不模拟机器断电、磁盘损坏、并发主控切换、授权签发或生产监督者。

2026-12-25 Windows、WSL 的 18 份输出逐行一致。dispatched 提交后和 effect 提交前均为 0 次写，effect 提交后和 receipt 提交前均为 1 次写。这四个现场两次均 confirm，未交付。其余 14 个均两次 finished、1 次写和 1 份持久接收。18 个同号异内容请求均 confirm，原记录未变。
