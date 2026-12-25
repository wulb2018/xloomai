# OS2 · 系统 SQLite 内存事务与资源生存期（186）

2026-12-25。[独立工具](probe.py) · [Windows 记录](windows.json) · [WSL 记录](linux.json) · [A 验收范围](../../../tests/scope/OS2-186-linux.md)

**约束失败时先保存错误，再做清理。** 本轮重复键在 step 返回 19，扩展码为 2067，连接仍处于事务中。finalize 也返回 19，但该语句已经消失。主动回滚之后再问连接，错误码已变成 0。

## 本机来源与离线复现

| 系统 | 固定加载位置 | 运行时 | 头文件证据 |
|---|---|---|---|
| Windows x64，Python 3.13.5 | GetSystemDirectoryW 返回的目录下 winsqlite3.dll，PE AMD64 | 3.53.4 / 3053004 | Windows SDK 10.0.22621.0 和 10.0.26100.0 的 um/winsqlite/winsqlite3.h 都标 3.43.2，均找到本轮 25 个声明。实际版本由运行库返回。 |
| WSL2 Ubuntu x86_64，Python 3.14.4 | /usr/lib/x86_64-linux-gnu/libsqlite3.so.0 解析到同目录 libsqlite3.so.0.8.6，ELF64 | 3.46.1 / 3046001，系统包 libsqlite3-0 3.46.1-9ubuntu0.5 | 未安装 libsqlite3-dev，/usr/include/sqlite3.h 不存在。未做 Linux 头文件编译核对。 |

使用 Python 标准库 ctypes 直接调 C 符号，Windows 使用 WinDLL，Linux 使用 CDLL。按绝对系统路径加载，Windows 限制依赖搜索到 System32 并复查模块实际位置，Linux 核对文件归属和写权限。只支持上述两种架构和布局，不从当前目录或 PATH 选 SQLite，不使用 Python 的 sqlite3 模块，不安装软件。快照的 system 段保存实际文件名、格式、架构、版本、完整 source_id 与逐项查到的 required 符号。缺少必需符号时停止并报告名称，系统版本不同需分别复查。

在工作树根目录运行。只接受内建样本。两端各启动两次驱动，每次进程顺序运行两轮新数据库。每端独立报告逐字节一致，两端的 observed 和 required 相等。15 秒是整个探测子进程的保护时限，超限由父进程终止并等待，不能据此宣称 SQL 已主动回滚或正常关闭。WSL 本轮以 UID/GID 65534 运行。

```powershell
New-Item -ItemType Directory -Force target | Out-Null
python -I -B -W error tools/abi/sqlite/probe.py > target/186-win.json
if ($LASTEXITCODE) { throw 'SQLite' }
git diff --no-index --ignore-space-at-eol tools/abi/sqlite/windows.json target/186-win.json
```

```bash
mkdir -p target
python3 -I -B -W error tools/abi/sqlite/probe.py > target/186-linux.json &&
git diff --no-index --ignore-space-at-eol tools/abi/sqlite/linux.json target/186-linux.json
```

## 数据和事务

固定 `:memory:`，READWRITE、CREATE、MEMORY、PRIVATECACHE。核对 main 没有磁盘文件名，并设置、读回 `PRAGMA temp_store=MEMORY`。无数据库路径参数、扩展加载、ATTACH 或用户 SQL。只在同一个连接中观察可见行数。

| 阶段 | 可见行数 | 自动提交 |
|---|---:|---|
| 建表 | 0 | 开 |
| 首次事务写入，随后提交 | 4 → 4 | 关 → 开 |
| 另写一行，显式回滚 | 5 → 4 | 关 → 开 |
| 再写一行后触发唯一约束，主动回滚 | 5 → 4 | 关 → 开 |
| 复用同一连接，再写入并提交 | 5 | 开 |

按标签唯一约束使用普通 INSERT，先写入 pending，再绑定重复的 hello。prepare 和 bind 成功，失败发生于 step。立即复制返回值、errcode 和 extended_errcode，再取 get_autocommit。未把单条语句失败等同于整个事务回滚。finalize 后 next_stmt 没有残留，查询仍能看到 5 行。回滚后 4 行，另一次提交后逐项核对所有已复制的列。表内没有 rolled、pending 或重复行。

| 最终标签 | UTF-8 字节数 | 第 2 个参数 | 读回列类型、长度和内容 |
|---|---:|---|---|
| hello | 5 | 二进制 | BLOB，4 字节，`41 00 FF 80` |
| 中文 | 6 | 非空指针，长度 0 | BLOB，0 字节 |
| unbound | 7 | 清除绑定后未提供 | NULL，0 字节 |
| 空文本 | 0 | bind_null | NULL，0 字节 |
| again | 5 | 二进制 | BLOB，1 字节，`00` |

绑定标记在 payload_binding 中保留。从结果列无法还原 NULL 源自未绑定还是显式绑定。BLOB 为零长时不读取指针，只认原始列类型和字节数。空文本仍为 TEXT。

## C 接口类型、方向和有效期

下表函数名均有 `sqlite3_` 前缀。D 为 sqlite3*，Q 为 sqlite3_stmt*，I 为 32 位 int，T 为 const char*，U 为 const unsigned char*，V 为 const void*，F 为析构回调指针 void (*)(void*)。参数默认传入，输出或消耗另标。所有库返回的指针都只在探测进程内使用。

| 入口及参数 | 返回 | 方向、持有者及有效期 |
|---|---|---|
| libversion()、sourceid() | T | 库持有，立即复制，以库加载期为界。 |
| libversion_number() | I | 按值复制版本号。 |
| open_v2(T, D* 输出, I, T) | I | 固定文件名和标志，默认 VFS。连接由调用者持有，失败若给出非空连接也要关闭。 |
| db_filename(D, T) | T | 借用文件名，在连接有效时立即检查。 |
| get_autocommit(D) | I | 读取该连接当时的自动提交状态。 |
| prepare_v2(D, T, I, Q* 输出, T* 可选输出) | I | 单条固定 SQL 的字节数，不取尾串。语句持有对连接的依赖。 |
| bind_text(Q, I, T, I, F)、bind_blob(Q, I, V, I, F) | I | 参数号从 1 开始，长度按字节。本轮 F 为 SQLITE_TRANSIENT，调用返回前复制。返回后覆盖输入缓冲，再 step 验证。没有传入真实析构回调。 |
| bind_null(Q, I) | I | 显式 SQL NULL。 |
| reset(Q)、clear_bindings(Q) | I | 先重置执行状态，再清除绑定。下一轮单独设置各参数。 |
| step(Q) | I | 100 为一行，101 为完成，失败时先复制错误。 |
| column_count(Q)、column_type(Q, I)、column_bytes(Q, I) | I | 列从 0 开始，先核对列数和类型，再按原类型读值及匹配长度。 |
| column_int64(Q, I) | sqlite3_int64 | 64 位有符号整数，按值复制。 |
| column_text(Q, I)、column_blob(Q, I) | U、V | 当前行只读借用，可能因转换、下一次 step、reset 或 finalize 失效。按 byte 数复制，不扫描二进制结束符，不跨等待点保留。 |
| errcode(D)、extended_errcode(D) | I | 连接上可变化的错误状态。与失败入口返回值一起保存，早于清理和后续 SQL。 |
| next_stmt(D, Q)、stmt_busy(Q) | Q、I | 从空值开始枚举借用的语句，另读是否仍在执行。枚举期间不销毁语句。 |
| finalize(Q 消耗) | I | 只能执行一次。即使重报上一次执行错误，也不能继续使用或再次释放原语句。 |
| close(D 成功时消耗) | I | 本轮 BUSY 后仍由调用者持有，清理依赖后再关闭。成功后不再调用。未使用 close_v2。 |

## 释放证据及对 X 的建议

第一行复制后，仍有一条查询在执行、另一条已准备但未执行，close 返回 BUSY（5）。继续读取并释放第一条，仅剩未执行的语句，close 仍为 5。该语句随后能查得 5 行。逐个 finalize，确认每轮 26 次准备与 26 次释放、枚举为空，最后 close 返回 0。关闭后只检查自有副本。

建议 X 将连接作为父资源，语句持有明确的连接依赖。关闭被拒时保留父资源的清理能力。语句释放分开报告“已消耗”和“执行错误”。每个连接串行调度，事务由同一所有者维持，在可能阻塞的 prepare、step、提交、回滚和关闭处安排等待点。把操作阶段、主码、扩展码和事务状态一起带回。跨等待点使用自有字节，区分空值、未给值和零长度。调用截止、取消请求、回滚完成和可释放应分别确认。

当前仅验证两个系统库的本机同步 C 接口。未实现 X 绑定，未验证磁盘持久化、并发竞争、忙等待策略、扩展、第三方部署、故障隔离、独立 Linux 或其他架构。
