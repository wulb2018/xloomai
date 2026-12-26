# L17、L18 · 受管进程和回环

独立复核归 A。仓库根先 cargo build --workspace，Windows 用 python，WSL 在本组 Linux 构建副本用 python3。两个入口均在临时目录编译，使用同一套真实 X 调用和受限嵌入宿主。

## L17

`python -B tools/os4/session.py` 只允许观察宿主自身。沿用 tools/os0/process-* 的 147 对照。双端均先 join 再取两路各 512 KiB 的输出，各保留 64 个正确字节，截断标记为真。重复 join 相同，早退 23，退出后再写为 broken_pipe。终端调到 96×32，子进程验证输入输出为终端，输出含 pty，宿主的重定向状态前后相同。结束后再开管道会话，配额逐轮归零。

树分支由辅助程序启动继承管道的第二层进程。零时等待未结束，收到 leaf 后 1.5 秒执行截止，6 秒内排空，无 8 秒后才会输出的 survived。Windows 用 strict_tree 与 ConPTY，实测退出 1。WSL 严格树明确拒绝且未启动，显式用 group 和 PTY 时实测信号 9。不覆盖主动脱组。实测本次和上次 PID 转为会话编号均不可查询，未强制系统分配同一 PID，不把此项记作真实 PID 复用。

### [A] L17 实际 PID 复用

在允许创建独立 PID、挂载和网络命名空间的 Linux 构建副本运行
`python3 -B tools/os4/session.py --reuse`。普通调用不改编号。只在 unshare 创建的
命名空间中执行，探测宿主必须是新空间的 PID 1，核对 /proc/self 及父子命名空间不同。
不要在外层手工设置计数器。

预热调度线程后在两次打开前各重设私有计数器。WSL 实测 early 与 dual 的 PID
均为 20002。只要求两个实际编号相等，线程也会占号，不把特定偏移写死。
前一任务退出码 23，后一任务退出码 0 且有截断。当前和上次 PID 均不能作会话凭据，
重复 join 结果相同。沿用双管道、超时、PTY 和撤权后资源核对。
另在临时副本尝试提取 resource 的 child.value 被 X0714 拒绝。未强制 Windows PID 重用。

## L18

`python -B tools/os4/network.py` 只使用 127.0.0.1、::1 临时端口。mcp.test 通过宿主固定表解析到本机，证书取自仓库本地测试样本，仅加入本次授权，不连接真实 MCP，不改系统信任库。成功路径须收到一个感叹号。错名时 X 的 net.tcp.open 返回错误，Windows 对端见应用数据前重置，WSL 见 BAD_CERTIFICATE。

UDP 按请求分三次投递，避免对不同来源的包假定全局顺序。6 字节截到 abc 且标明 truncated，第二端口被拒，原端口空报文仍为 whole，之后 25 ms 空闲等待返回 none。最后撤权并等待排空。未用独立 Linux 主机验证双机双向。
