# OS2 · C 工作线程、回调撤销和排空（174）

2026-12-25。接 [168 同步调用](DYNAMIC.md)。[Windows 记录](lifetime-windows.json)与 [WSL 记录](lifetime-linux.json) 除目标和 Rust 版本外相同。[独立验收范围](../../tests/scope/OS2-174-linux.md)。

**停止接纳后仍可能有回调在途。** 旧代停止时接收 2、在途 1。放行后在途降为 0，此时旧生产者还可发通知，尚不能释放。只有确认 C 线程已经退出、回调全部返回，宿主才释放上下文及库。

## 顺序与实测

[本机 C 库](producer.c) 以 Windows 的 _beginthreadex 或 Linux 的 pthread_create 为每代创建一个工作线程。宿主仅允许一项待确认命令。Windows 自动复位事件或 Linux 信号量分别传递命令和回调返回确认。确认由 C 在收到回调返回值后发出。[Rust 宿主](lifetime.rs) 核对每次进入（包括被拒绝的通知）都在不同于登记方的线程。屏障固定通知 2 的交错，无需按运行速度推测顺序。

| 步骤 | 受控动作 | 两端记录 |
|---|---|---|
| 1 | 同一个逻辑键先绑定第 1 代，交付 1 | 接收 1，在途回到 0 |
| 2 | 2 进入后，工作线程在锁外等控制方放行 | 已接收 2，在途 1 |
| 3 | 登记方撤销并重复停止，随后才放行 2 | 两次都无当前接纳者，在途仍为 1。收到 C 的返回确认后在途 0，未排空 |
| 4 | 旧生产者发送 3，登记方再把原键绑定到第 2 代 | 3 被拒绝。切换前旧代已接纳的回调全部返回，旧上下文仍有效 |
| 5 | 旧生产者再发 4，再用旧代凭据停止 | 旧代累计拒绝 2，第 2 代仍可接纳 |
| 6 | 新生产者正常交付 5，在 6 的回调内请求停止 | 自停时接收 2、在途 1，回调不等待自身。返回后在途 0 |
| 7 | 新生产者发送 7 | 拒绝 1，两个上下文的接收数据均不再变化 |
| 8 | 由登记线程对两代分别发终止命令，再等线程退出 | 发命令时尚未确认排空。两次 join 成功后才释放两个上下文，再关闭库 |

`normal.events` 按发生顺序记录。`generation` 表示本次检查的代，`current` 是同键当前接纳代，0 表示关闭。`stop_requested` 和关闭接纳在同一把锁下完成。`producer_stop_sent` 单独记录生产者终止命令，不能据此推断线程已退出。`received`、`rejected` 按代累计，`in_flight` 只计已接纳且未完成处理的回调。拒绝路径也要返回 C，不能只看计数器。`drained` 要求已请求停止、该代不再接纳、在途为 0 且该生产者已 join。

## 数据和代码的寿命

- C 拥有线程、信号对象和工作记录。每次通知只借出栈上的四个字节。Rust 当场复制，接纳的数据归各代独立队列所有。线程退出后仍能核对第 1 代标记 1、2 和第 2 代标记 5、6，后三字节始终是 `00 FF 80`。
- 宿主持有两个固定地址的 Arc 上下文，C 只借用。登记代不可变，接纳与撤销共用同一把锁。登记线程在两个生产者均退出后才放下上下文。回调代码在宿主内，使用 extern "C" 和强制 `-Cpanic=abort`。探测不允许异常展开穿过 C。断言失败终止独立进程。
- 库只从本轮新建目录的固定绝对路径加载，校验文件类型、规范化路径和宿主所在目录。只查找 abi_start、abi_post、abi_take、abi_join。符号作用域结束后才检查 FreeLibrary 或 dlclose 成功。未使用释放后的地址，也没有根据地址推断实际卸载。
- 故意阻塞的一轮保持 2 在途，不放行屏障。[父进程](lifetime.py) 验证停在 repeat_stop 的事件前缀，2 秒到期后终止并等待整个子进程。`blocked.killed_and_reaped` 为真，`release_observed` 为假。这是回收进程的证据，不能当成主动排空或正常关闭。
- 这里只用可协作的自建生产者。若第三方不能保证不再回调或不能确认线程退出，应保留所需代码与上下文，或预先放入可独立终止的进程。超时本身不足以安全卸载。未验证第三方库、X 绑定、实际换线与授权、进程隔离安全性或独立 Linux。两代线程可同时存在，本轮未穷举多生产者竞态。屏障只用于实验编排。

## 离线复现

在工作树根目录运行。使用 Python 3.10+，本地 Rust 与 C 工具链，Windows 用 VS 2022 x64 Developer PowerShell 7。WSL 由 root 启动驱动时用 setpriv 将宿主降为 65534，禁止提权。沿用 168 的临时目录与编译命令封装，旧源码、快照和产品不变。

```powershell
New-Item -ItemType Directory -Force target | Out-Null
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B -W error tools/abi/lifetime.py $rustc > target/174-win.json
if ($LASTEXITCODE) { throw 'callback lifetime' }
git diff --no-index --ignore-space-at-eol tools/abi/lifetime-windows.json target/174-win.json
```

```bash
source ~/.cargo/env
mkdir -p target
python3 -B -W error tools/abi/lifetime.py "$(rustup which rustc)" > target/174-linux.json &&
git diff --no-index --ignore-space-at-eol tools/abi/lifetime-linux.json target/174-linux.json
```

本轮使用 Windows MSVC 19.44 / Rust 1.95.0、WSL GCC 15.2 / Rust 1.100.1。每端独立重建两次，每份构建顺序启动 3 次正常进程（每次限 10 秒）及 1 次阻塞进程。正常轮的完整记录一致才折叠为一份。两次重建的报告在各自平台逐字节一致，不含机内路径、地址、线程号或运行时长。
