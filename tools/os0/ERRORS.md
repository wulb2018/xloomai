# OS0 · 系统错误、读取结果与进程终态（150）

2026-12-25，C12，关联 C03、C05、C08。以下证据分三层，不能把编译通过算作调用，也不能把重建的错误算作新的系统失败。

| 证据 | 来源与范围 |
|---|---|
| [同版引用](error-api.json) | 复用 [126](METHODS.md)、[132](PATHS.md) 的 Rust 1.100.1，WSL 编译器对 Windows MSVC 和 Linux GNU x86_64 各做元数据编译。 |
| [Windows](errors-windows.json)、[WSL](errors-linux.json) 中 source 为 150 | Rust 1.95.0 与 1.100.1 各实际运行两次，仅用内存构造 io::Error 与 Cursor。 |
| source 为 141、147 | 分别读取 [文件行为](FILES.md) 与 [进程行为](PROCESS.md) 的原始 JSON。`sources` 记录各自的版本、提交和将 CRLF 统一为 LF 后的 SHA-256。未重跑这两套实验。 |

## 接口与变体

[提取程序](error_api.py) 读取五页 rustdoc，沿用 132 的稳定性识别、归档校验、目标 cfg 和编译检查，按完整路径保存项目。`checked` 是通过编译的目标，`unchecked` 是未编译项目。`executed` 为空，表示该引用清单未逐项执行。原有 ExitStatus.success 和 code 仍由 126 统计。

| 项 | 稳定 | 实验 | 稳定引用目标 |
|---|---:|---:|---|
| std::io::Error 自身方法 | 10 | 0 | 两端 |
| std::io::ErrorKind 公开变体 | 39 | 4 | 两端 |
| Windows ExitStatusExt | 1 | 0 | Windows |
| Unix ExitStatusExt | 6 | 0 | Linux |
| Windows ExitCodeExt | 0 | 1 | 未编译 |

Windows 引用 50 项，Linux 55 项。以上条目未见弃用或状态不明。实验项为 FilesystemLoop、InProgress、TooManyOpenFiles、InputOutputError 和 Windows ExitCodeExt.from_raw。未验证实验能力、隐藏或未来变体、所有泛型实参和运行语义。ErrorKind 标有 `non_exhaustive`。提取时用当前页的枚举声明交叉核对变体小节，没有固定数量断言。

## 错误的来源和码

`errors` 的 `operation` 对应原快照区段和键，或内存构造步骤。`system_returned` 按证据记录此次错误是否来自实际系统操作。`raw_domain` 只在保留数值时指定，Windows 使用 win32，Linux 使用 errno。以下为当次观察，不能据名称补码。

| 操作 | 可移植类别 | Windows | Linux |
|---|---|---|---|
| 141 打开缺失文件、移名后查旧路径、跟随悬空链接 | NotFound | 2 | 2 |
| 141 同名排他创建文件 | AlreadyExists | 80 | 17 |
| 141 重复创建目录 | AlreadyExists | 183 | 17 |
| 141 限制权限后新开写 | PermissionDenied | 5 | 13 |
| 141 创建硬链接 | PermissionDenied 仅见于 Windows | 5 | 成功，无错误 |
| 147 启动不存在的程序 | NotFound | 未记录 | 未记录 |
| 147 提前关闭管道读端后写入 | BrokenPipe | 未记录 | 未记录 |

- `present` 表示有原始码。141 的实际失败保存了码，`system_returned=true`。150 的 `reconstructed` 只将原记录的各个不同数值传给 from_raw_os_error，也有原始码，但 `system_returned=false`。
- `absent` 表示已调用 raw_os_error，确认返回 None。Error::new 构造的 NotFound、AlreadyExists、PermissionDenied、BrokenPipe 和 TimedOut 均为此类。`not_recorded` 表示 147 当时未保存码，是否直接由系统返回也留为 null。两种情况不能用同一个零值表示。
- `synthetic_raw` 用 i32::MAX，即 2147483647。两端均保留该值，类别落入本工具的 `unmapped` 分支。`rust_kind_debug` 当次显示 Uncategorized，只供诊断，不作为可匹配的稳定变体或序列化协议。该数字是合成值，不能断言未来永远未知。

## 读取和退出

141 的零长请求与越过末尾后的非零请求都返回 0。147 则在管道写端关闭后观察到 EOF。150 内存游标只有 AB，请求 4 字节先成功返回 2，再请求 4 字节成功返回 0。复位后要求读满 4 字节得到 UnexpectedEof，未携带系统码。普通短读不等于失败，零长度请求不能证明已到末尾。

`process` 保留 147 的 9 个直接子进程终态和 1 次启动失败。正常退出为 0，主动非零退出为 23。启动失败没有子进程终态。提前关管道的写方处理 BrokenPipe 后仍正常退出。到达探测设定的 100 ms 限时时，父进程主动请求停止并等待，Windows 得到退出码 1，Linux 无普通退出码、信号 9。这不是系统返回的 TimedOut 错误。147 未保存原始等待状态字，不能用扩展函数倒推。Windows 数字 1 不能单独用来识别停止原因。

**建议 X 侧分开保存**操作、来源、可扩展类别、原始码状态、错误域及数值。未知类别应可往返，不用展示文本做分支。读取保留请求量、实际完成量和是否要求读满。进程启动失败、停止请求及其原因、最终退出码或信号、等待回收证据分开。未观察到的字段留空，不因请求停止就确定退出原因。

## 离线复现

从工作树根运行。使用已安装 Python 3.11+、本地 rustc 与链接器，先备好 `target/` 及 126 已校验的 `target/os0-win-std.tar.xz`。不下载组件。以下仅重建本次清单和结果。旧清单可按 126、132 各自命令复现。

```powershell
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B tools/os0/errors.py $rustc > target/150-win.json
if ($LASTEXITCODE) { throw 'errors' }
git diff --no-index --ignore-space-at-eol tools/os0/errors-windows.json target/150-win.json
```

```bash
source ~/.cargo/env
python3 -W error -B tools/os0/error_api.py target/os0-win-std.tar.xz > target/150-api.json &&
git diff --no-index --ignore-space-at-eol tools/os0/error-api.json target/150-api.json
python3 -B tools/os0/errors.py "$(rustup which rustc)" > target/150-linux.json &&
git diff --no-index --ignore-space-at-eol tools/os0/errors-linux.json target/150-linux.json
```

[汇总程序](errors.py) 只读指定平台旧快照，[内存程序](errors.rs) 仅接收已记录的整数。二者均不按错误文本推断数值。
