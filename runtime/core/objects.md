# 按对象放行文件与目录

见 [文件规范第 8 节](../../spec/fs.md)。宿主分别绑定 std.os.Files@1 和 std.os.Directory@1。现有 Folder、Readers 和命令行开关都不提供这两个接口。

```rust
use x_files::objects::{Root, Rights};
let rights = Rights { write: true, ..Rights::default() };
rt.allow_files("save.Save", "files", Root::directory(&path, rights)?, wait)?;
rt.allow_directory("save.Save", "dir", Root::directory(&path, Rights::default())?, wait)?;
```

由宿主选定受信的绝对路径及其祖先。单文件使用 Root::single(&path, Access::Read)，只能按该模式打开 single。目录默认只读。write 允许创建、更新、追加、改名和同目录发布（含可选的旧目标备份）。额外的 links 允许显式建链接，permissions 允许读权限，修改权限还要求 write。recycle 和 delete 分别授权。桌面回收仅接收能安全转交的文本普通文件，失败不回退到永久删除。

路径逐段相对目录句柄解析，最多 256 层。隐藏名、保留名、链接穿越均拒绝。Linux 用 /proc/self/fd 重开已确认的普通文件，Windows 用 NT 相对打开，要求本地磁盘。目录枚举最多 16384 项，还受接口字节限制。文件借用与 Readers 共用实例配额和排空机制。单次读写最多 4 MiB。写入、改名等外部效果不会随调用取消而回滚。

发布前后分别记录文件同步、备份、可见性和目录同步。Windows 上目录刷新可能被系统拒绝，此时先检查 visible，切勿盲目重试。备份使用独占硬链接。Linux 的名字核对与 renameat2、unlinkat 分属不同系统调用，不能排除外部进程在最后一次核对之后换名。请使用宿主控制写入的目录，不把这个接口当作隔离敌对本地写入者的沙箱。
