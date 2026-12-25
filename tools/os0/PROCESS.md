# OS0 · 直接子进程、参数和管道（147）

2026-12-25，C08、C04、C03。[Windows 快照](process-windows.json) 在 x86_64-pc-windows-msvc Rust 1.95.0 上运行，[WSL 快照](process-linux.json) 在 x86_64-unknown-linux-gnu Rust 1.100.1 上运行。每端同一程序在两个新建空目录中各跑一次，结果一致才输出 JSON。实际运行版本不同。这里只观察本机 Rust 父子程序，未调用 X。

## 离线复现

在仓库根使用现有 rustc、链接器和 Python 3，不依赖 Cargo 或第三方包。先有 `target/` 再重定向。Windows 用 PowerShell 7。

```powershell
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B tools/os0/process.py $rustc > target/147-win.json
if ($LASTEXITCODE) { throw 'probe' }
git diff --no-index --ignore-space-at-eol tools/os0/process-windows.json target/147-win.json
```

WSL 用 Bash。默认身份为 root 时，[驱动](process.py) 使用已有编译器构建后，借助 setpriv 降至 65534、清除附加组并禁止获取新权限，再启动探测。

```bash
source ~/.cargo/env
python3 -B tools/os0/process.py "$(rustup which rustc)" > target/147-linux.json &&
git diff --no-index --ignore-space-at-eol tools/os0/process-linux.json target/147-linux.json
```

[探测程序](process.rs) 通过自身的绝对可执行文件名和逐项参数进入固定模式，不拼命令，不经过命令解释器。启动失败项只尝试临时目录内未创建的绝对文件名。Windows 临时目录在 `target/` 下，WSL 在 `/var/tmp` 下。驱动只清理自己的目录，结果没有 PID、工作目录绝对路径和环境转储。

## 实测结果

| 项目 | 两端观测 |
|---|---|
| args | 7 个参数逐项相等，包括空串、含空格、内嵌双引号、尾反斜杠、含空格且以反斜杠结尾、中文、反斜杠紧邻双引号。具体字符见 JSON 的 sent 和 received。 |
| override | 合成环境中保留 keep，指定空串、将 parent 改为 child、移除已有键，缺失键仍缺失。 |
| clear | 先显式添加再 env_clear，指定的 5 个键全部缺失。 |
| 目录和隔离 | 两个环境样本均在临时目录下的 child 子目录运行。父进程前后工作目录相等，5 个合成键的值相等。 |
| empty、binary | 辅助模式先读完预定的 0 或 5 字节，用单字节 R 应答。此时写端仍开，轮询尚未退出。父进程关闭写端后，子进程再读 1 字节返回 0，原样回传空输入或 [65,0,255,128,66]。 |
| early | 父进程先关闭标准输出管道读端，再用一个字节通知子进程写入。写方在 stderr 报 BrokenPipe，已处理错误后正常退出。 |
| dual | 子进程用两条线程分别写 stdout 的 0xA5 和 stderr 的 0x5A，父进程并行排空。每路 16384 字节，长度和全部内容正确。不记录两路先后。 |
| nonzero、missing | 正常模式退出码 0，主动非零退出码 23，未创建的绝对程序名返回 NotFound，无子进程退出状态。 |
| hold | 就绪后保持输入写端打开，轮询 100 ms 仍未完成，父进程请求停止，再轮询到终态并等待回收。Windows 退出码 1，WSL 无普通退出码、信号 9。 |

驱动给 Rust 父进程显式传入合成环境。按 JSON 的 `env.keys` 顺序，初始为 `keep, parent, parent, parent, <missing>`。覆盖后为 `keep, "", child, <missing>, <missing>`。`<missing>` 仅是此次固定样本的缺失标记。未枚举系统环境，未改父进程变量。`child_cwd` 检查子进程当前目录的最后一个分量，快照不写真实路径。

## 限制和 X 侧合同

- 一轮顺序运行 9 个直接子进程及一次启动失败尝试，任一时刻至多 1 个辅助子进程。每个子进程从成功启动后设置 3 秒观察期限。读取管道各限 32 KiB，额外读取 1 字节检测超限。就绪标记单独消费。没有压力、长跑或任意命令入口。
- 每个成功启动的子进程先用 try_wait 观察终态，再 wait 两次核对结果。超时模式的停止请求与取得终态分别记录。正常返回、出错提前返回或展开时，持有子进程的对象都会检查未退出状态、必要时尝试终止并等待。3 秒限于观察阶段，不保证系统调用、回收或整个构建过程的硬时限。未验证父进程被强杀后的清理。
- 适合作为接口要求的是参数边界、空值与缺失可区分、独立配置子进程环境和目录、按字节传输、关闭写端、同时消费两路输出、启动失败和退出状态分开、停止后仍可等待。读到 EOF 取决于写端是否全部关闭，不能用一次空输入代替。双路无全局顺序承诺。
- Windows 退出码 1 和 Linux 信号 9 是本次停止的结果。不能由退出码 1 反推一定超时。X 应另记停止原因，并保留平台状态。需另定输出超限、超时与自然退出竞争、句柄继承和取消后的排空规则。
- Windows 只验证 Rust 子程序如何解释参数，未覆盖其他程序的参数解析。未验证非文本参数、进程树、伪终端、权限隔离、独立 Linux 主机或跨用户运行。
