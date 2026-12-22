# M6 共享内存与 SDK

外部进程创建一块命名内存，X 的 `from shared` 按名字打开它。偏移 0 就是数据的第一个字节。X 线使用 [types.md 9.3](../spec/types.md) 规定的类型和布局，宿主负责[织入检查、读写、复原](../spec/xir.md)。外部程序用 Windows x64 或 Linux x64 的动态库 `x_membrane`，它由 `runtime/membrane-abi` 编译出来。`.xs` 镜像在这两个系统上都能织入。

## 在 Windows 上运行 PerfTuner

在仓库根目录用 PowerShell 操作。需要 Rust MSVC、MinGW-w64 的 64 位 GCC、Go 和 64 位 Python 3。Go 通过 cgo 链接同一个共享库。以下命令只在当前终端设置环境变量。

```powershell
cargo build -p x_membrane_abi -p x -p xhost
target/debug/x.exe build spec/examples/perf_tuner.x --out target/m6
gcc -Imembrane/include membrane/examples/fps.c target/debug/x_membrane.dll -o target/debug/fps.exe
$env:CGO_ENABLED = '1'
$env:GOARCH = 'amd64'
$env:CC = 'gcc'
$env:CGO_LDFLAGS = "-L$((Resolve-Path target/debug).Path.Replace('\','/'))"
Push-Location membrane/go
go build -o ../../target/debug/engine.exe ./cmd/engine
Pop-Location
target/debug/engine.exe
```

看到 `engine ready` 后保持进程运行。在仓库根目录打开第二个终端。

```powershell
$env:PYTHONPATH = "$PWD\membrane\python"
target/debug/fps.exe 68
python membrane/examples/observe.py target/debug/xhost.exe --wait-ms 2000 target/m6/perf_tuner.PerfTuner.xs
target/debug/fps.exe
```

Go 引擎创建 36 字节。C 程序把帧率改成 68。Python 启动宿主并观察引擎。织入期间模式变成 1，画质偏移依次为 4、3、2。宿主退出前拆出，模式和偏移恢复到 0。把帧率改为 40 再运行可看到每次 trial 都复原。回到第一个终端按回车关闭引擎。

[音量示例](examples/audio.x) 在同一块内存里读写嵌套记录，两个端口共享音量层栈。保持引擎运行，在第二个终端执行以下命令。

```powershell
target/debug/x.exe build membrane/examples/audio.x --out target/m6
@'
from xmembrane import Segment
with Segment.open("x_portal_engine", writable=True) as s:
    s.put(16, "BBH", 255, 2, 3)
    s.put(32, "f", 0.9)
'@ | python -
target/debug/xhost.exe --wait-ms 2000 target/m6/audio.Voice.xs target/m6/audio.Mute.xs
```

偏移 16 的两个非零标志读成两个 true。Voice 把规范化的副本写到偏移 20，并把音量降到 0.5。Mute 在上面压一层 0。两根线都拆出后音量恢复为 0.9。

## Linux 或 WSL 的外部进程

在 Linux 终端、仓库根目录执行。用独立的构建目录，避免与 Windows 的产物冲突。

```sh
cargo build -p x_membrane_abi --target-dir target/m6/linux
export LD_LIBRARY_PATH="$PWD/target/m6/linux/debug"
export CGO_ENABLED=1 CGO_LDFLAGS="-L$LD_LIBRARY_PATH"
export X_MEMBRANE_LIB="$LD_LIBRARY_PATH/libx_membrane.so"
export PYTHONPATH="$PWD/membrane/python"
gcc -Imembrane/include membrane/examples/fps.c -L"$LD_LIBRARY_PATH" -lx_membrane -o target/m6/linux/fps
(cd membrane/go && go build -o ../../target/m6/linux/engine ./cmd/engine)
target/m6/linux/engine
```

在另一个 Linux 终端设置相同的环境变量，运行 `target/m6/linux/fps 66`。用 Python 打开 `x_portal_engine`，用 `s.get(8, "f")` 读取帧率。WSL 里的共享区和 Windows 的同名共享区相互独立。

## 等待变化

一方写入后，另一方可以马上醒来，不用隔一会儿看一次。规则只有一句：**等到这几个字节和我上次读到的不一样。** 开始等的时候已经不一样，就立刻返回，所以“先读、再等”之间的写入不会漏掉。

```python
import struct
from xmembrane import Segment

with Segment.open("jobs", writable=True) as s:
    done = s.read(4, 4)
    while True:
        if not s.wait(0, done, timeout=5):   # 偏移 0 是对方每次加一的序号
            continue                         # 5 秒内没有新任务
        done = s.read(0, 4)
        ...                                  # 处理偏移 8 开始的内容
        s.write(4, done)                     # 偏移 4 是应答，对方等它
```

- **等序号，不要等内容。** 连续几次写入可能只醒一次，改了又改回原值可能看不到。所以先写内容，最后把序号加一；对方应答以后再写下一份。
- SDK 的写入和 X 线的 `<~` 都会自动通知。绕过 SDK 直接写内存的程序，写完要调用 `xm_notify`。忘了调用或者写完就崩溃时，等待的一方最多晚一秒发现。
- 等待期间，同一个句柄的其他线程照常读写。
- 关闭句柄前要先叫回等待的线程。Go 的 `Close` 和 Python 的 `close` 会自动处理；C 要先调用 `xm_cancel`，等那些线程返回后再 `xm_close`。
- Windows 上，每块共享区最多 64 个等待同时进行，超过时报错。Linux 没有限制。
- X 线里写 `wait 依赖.字段 != 旧值`，规则相同，见 [types.md 9.3](../spec/types.md)。

## 创建者的来去

X 线把共享区当作一个依赖：创建者还没有启动时等着，出现了就激活，创建者关闭或者崩溃就停用，重新创建以后再激活。详见[运行时说明](../runtime/README.md)的“I2 膜的来去和等待”。

- **正常关闭**马上通知所有正在看着这块共享区的程序。**崩溃**时宿主约 1 秒内发现。
- 宿主停下用它的线以后就关闭这块共享区，所以创建者重启后可以重新创建。Windows 上要等所有程序都关闭了名字才能重用：创建时如果名字还被占着、但上一个创建者已经离开，会先等最多 3 秒。
- 宿主用进程号和启动时刻判断创建者还在不在，所以两者要在同一个系统里。Linux 上放在两个容器里、只共享 `/dev/shm` 时，会被当作已经离开。

## 调用约定

| SDK | 创建、打开 | 字节操作与释放 |
|---|---|---|
| [C](include/x_membrane.h) | `xm_create(name, size)`、`xm_open(name, writable)`，失败返回 NULL | `xm_size`、`xm_read`、`xm_write`、`xm_close`。读写返回 0 或 -1。`xm_wait` 返回 1（变了）、0（超时）或 -1，毫秒数为负表示不限时。另有 `xm_notify`、`xm_cancel`。失败后在同一线程用 `xm_error()` 取 UTF-8 文本 |
| [Go](go/segment.go) | `membrane.Create(name, size)`、`membrane.Open(name, writable)` | `Size()`、`Read(offset, dst)`、`Write(offset, src)`、`Wait(offset, old, timeout)`、`Notify()`、`defer s.Close()`。传递指针，勿复制句柄 |
| [Python](python/xmembrane.py) | `with Segment.create(name, size) as s`、`with Segment.open(name, writable=False) as s` | `size`、`read(offset, n)`、`write(offset, data)`、`wait(offset, old, timeout=None)`、`notify()`。按 struct 格式使用 `get` 返回元组、`put` 写入。可用 `X_MEMBRANE_LIB` 指定共享库绝对路径 |
| [Rust](src/lib.rs) | `x_membrane::Segment::create`、`Segment::open` | `size`、`read`、`write`、`replace`、`wait`、`notify`、`cancel_waits`，最后一个持有者释放时关闭 |

- 使用 UTF-8 本地名，最多 200 字节。`Local\foo` 与 `foo` 相同。不接受空名、路径、NUL 和保留前缀 `xloom.lock.`、`xloom.meta.`、`xloom.wake.`。创建时容量为正，初始内容为零。同名已存在时创建失败。只读句柄拒绝写入。C 调用者要保证缓冲区长度有效，等所有操作结束后关闭一次。
- 当前平台使用小端本机布局。标量按自然对齐，用一次同宽操作读写。记录按 C 布局，注意填充和末尾对齐。两个独立调用之间数据可能改变。要协调多个字段可用序号。SDK 与宿主共享区锁，直接写底层映射的程序无法参与这把锁。
- Windows 数据映射使用声明的名字。另有 64 字节的说明 `Local\xloom.meta.foo`，保存格式标记 `XMEM0002`、原始容量、变更计数和等待登记。单独记容量，是为了避免按页取整导致越界漏检。`Local\xloom.lock.foo` 用于同步，`Local\xloom.wake.foo.<0 到 63>` 用于叫醒等待的一方。请让 SDK 创建映射。只有数据映射、缺少容量信息时宿主拒绝打开。最后一个句柄释放后名字可重用。
- Linux 使用 `/dev/shm/xmem2.<uid>.foo`、0600 权限、共享映射和文件锁。偏移 0 起是数据，文件的最后 64 KiB 开头放着同样的说明，中间的空洞不占内存。创建者正常关闭后移除名字，已有映射仍有效。创建者异常退出会留下文件，由下一个创建者清掉。使用期间不要从外部截断或替换文件。
- 一个 Runtime 内按共享区名和字节范围检查占用。不同宿主进程各自管理线。外部程序改值后，拆出用比较并恢复保护新值，比较失败时保留外部值并报告 Drift。外部先改后又改回相同字节时无法仅凭字节比较判断改动。
- 共享区格式在 `XMEM0002` 有变化，和更早的动态库互相打不开，会报错。所有程序要用同一版 `x_membrane`。
