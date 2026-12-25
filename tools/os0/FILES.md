# OS0 · 本机文件、游标与目录（141）

2026-12-25，C05、C06。对同一份 [Rust 程序](files.rs) 在两端各运行两次，每次使用独立空目录。每端两次结果相同才生成快照。字节以十进制数组保存。没有把 126、132 的引用编译结果当作本机运行结果。[135 的合成路径](LEXICAL.md) 未用于文件操作。

| 快照 | 实际工具链和存储 | 权限 |
|---|---|---|
| [Windows](files-windows.json) | Rust 1.95.0，x86_64-pc-windows-msvc，NTFS | 本地受限非管理员令牌，硬链接创建被拒绝 |
| [WSL](files-linux.json) | Rust 1.100.1，x86_64-unknown-linux-gnu，ext4 | 非 root，生效能力集为空。未在挂载的 Windows 盘操作样本 |

平台、Rust 版本和权限均不同。下表区分标准库规定的行为和这两次本机观测。没有测独立 Linux 主机、网络卷、并发竞争、崩溃持久性或实际占用的磁盘块数。

## 离线复现

从仓库根使用已安装的 Python 3、rustc 和本机链接器，不用 Cargo 或外部包。Windows 运行 PowerShell 7，使用普通非管理员会话和本地固定盘。先确保 `target/` 已存在。若权限或工具链版本不同，请保留新结果并检查具体差异。

```powershell
$rustc = & "$HOME/.cargo/bin/rustup.exe" which rustc
python -B tools/os0/files.py $rustc > target/141-win.json
if ($LASTEXITCODE) { throw 'probe' }
git diff --no-index --ignore-space-at-eol tools/os0/files-windows.json target/141-win.json
```

Linux 使用 Bash、findmnt 和本地 `/var/tmp`。建议直接使用普通账户。本机已有的 WSL 工具链由默认 root 账户管理，[驱动](files.py) 在该环境下只用默认身份编译，随后用 setpriv 切换至 65534、清除附加组并禁止获取新权限。创建样本前检查实际身份和生效能力。不得为通过缺权限项目改用管理员或修改系统设置。

```bash
source ~/.cargo/env
python3 -B tools/os0/files.py "$(rustup which rustc)" > target/141-linux.json &&
git diff --no-index --ignore-space-at-eol tools/os0/files-linux.json target/141-linux.json
```

驱动分别创建编译用和样本用临时目录。Windows 使用工作树的 `target/` 下独立临时子目录，Linux 使用 `/var/tmp` 下独立子目录。Rust 再排他创建 `fixture`，只用固定相对名。符号链接只指向同目录生成的普通文件。驱动只清理自己创建的临时目录。错误按 Rust 类别和系统编号记录，缺权限时不重试提权。输出不含机器路径、用户名、句柄或随机目录名。

## 文件与位置

按 `[原句柄, try_clone 克隆, 另行打开]` 记录位置，单位为字节。初始文件是 ASCII `abcdef`。按位置读取完成后将原句柄显式定位回 1，再做克隆实验。

| 操作 | Windows | Linux |
|---|---|---|
| 打开缺失文件 | NotFound (2) | NotFound (2) |
| 排他创建空文件，写 6 字节，再排他创建同名文件 | AlreadyExists (80) | AlreadyExists (17) |
| 普通 create 打开同名项，不截断 | 保留 abcdef | 保留 abcdef |
| 初始位置 | [1,1,0] | [1,1,0] |
| 从偏移 3 读取 2 字节 | seek_read 得 de，位置 [5,5,0] | read_at 得 de，位置 [1,1,0] |
| 克隆读 bc，独立句柄再读 ab | [3,3,0] → [3,3,2] | [3,3,0] → [3,3,2] |
| 追加句柄定位到 0 后写 ! | 返回 1，abcdef!，位置 7 | 相同 |
| 截断，写 AB，回到 0 后做零长读写 | 截断时为空，零长读写均返回 0，位置 0，仍为 AB | 相同 |
| 定位到 5，读 1 字节，再写 Z | 定位后长度仍为 2，读到 0 字节，写后为 [65,66,0,0,0,90] | 相同 |

**标准库合同。** 本机 rustdoc 的 `fs/struct.OpenOptions.html` 说明 create_new 原子排他、append 在末尾写。`fs/struct.File.html` 中 try_clone 共享底层句柄和位置。`os/windows/fs/trait.FileExt.html` 的 seek_read 改变当前位置，`os/unix/fs/trait.FileExt.html` 的 read_at 不改变当前位置。偏移独立于当前游标并不保证调用后游标保持。两者都可能短读。单次返回长度、追加后位置、空洞读出的字节和系统错误编号是本轮观测，不能外推并发追加的记录原子性。

## 目录与权限

- 重复创建目录均报 AlreadyExists，系统编号分别为 183 和 17。普通文件和目录的目录项类型、目录项元数据、跟随与不跟随元数据一致。符号链接的目录项、DirEntry.metadata 和 symlink_metadata 均为链接，metadata 跟随到文件。目标移名后，两端不跟随仍为链接，跟随报 NotFound (2)。
- Linux 硬链接的类型为普通文件。向原文件追加后，硬链接也读到 abcde，原文件移名后仍可读。Windows 创建硬链接报 PermissionDenied (5)，具体拒绝层未确定。没有 Windows 后续硬链接观察，不能推断 NTFS 缺少该能力。
- 初次读取 abc 后追加 de。已取得的 Metadata 长度两端仍为 3。再次询问同一 DirEntry，Windows 仍为 3、Linux 为 5。重枚举和按路径重新查询两端均为 5。rustdoc `fs/struct.DirEntry.html` 说明 metadata 不跟随符号链接，且两端实现的查询成本不同。不要把旧目录项当作总能反映最新状态的保证。
- Windows 只改变本次文件的只读属性，Linux 模式由 0644 调至 0400。两端重新打开读均成功，重新打开写均为 PermissionDenied（5 / 13）。恢复原权限后重新打开写成功。实验不涉及既有可写句柄、ACL、其他用户或父目录删除权限。

## X 侧须明确的合同

1. 区分共享位置的克隆、独立打开和显式偏移读取。若承诺偏移读取不改共享游标，Windows 必须另做保证。简单地定位后恢复会暴露并发窗口。
2. 区分普通创建、排他创建、截断、追加、零长请求与非零请求到达 EOF。写入与读取都要保留实际完成的字节数。
3. 目录项信息要说明是快照还是刷新结果，读取目标要显式选择是否跟随链接。语义错误类别和原始系统编号分开保存。只读属性与 Unix 模式不互相替代。
