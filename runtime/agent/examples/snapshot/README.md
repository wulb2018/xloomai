# 私有目录中的 XKV2 事务

在正式仓库根执行。每个数据库使用事先创建的专用私有目录。仅运行自己核对过的本地镜像，保留同名工具说明。以下使用 POSIX shell，Windows 也可直接执行对应的 .exe。

```sh
cargo build --locked -p x_agent --example snapshot
target/debug/x build spec/extensions/toolbox --locked --offline --out target/toolbox
mkdir -m 700 target/private-db
db() {
  target/debug/examples/snapshot target/toolbox/toolbox.Toolbox.xs target/private-db "$@"
}
db create
printf '%s' '[{"key":"one","value":"AAH/"}]' | db commit 0
db snapshot
printf '%s' '[{"key":"one","value":null}]' | db commit 1
```

create 只建新库。upgrade 从标准输入读取原始 XKV1，生成独立新库并保留原件。snapshot 返回序号和全部行。commit 从标准输入读取最多 127 项变更，值按 Base64 编码，null 删除。序号冲突须重新读取并由调用方决定是否重试。

- 宿主只调用 [Toolbox](../../../../spec/extensions/README.md) 第 1 版的 create、convert、snapshot、commit。包静态编入，各版镜像和说明分目录保留。每次启动新进程，不开放网络、程序、文件线或动态协议注册。路径来自部署者，不从输入记录拼接。
- 目录必须在本地文件系统上，由宿主独占管理。不得让其他程序替换目录、写入硬链接或绕过锁。固定保留 snapshot.lock、snapshot.xkv2 和 snapshot.pending。所有读写都尝试独占锁，忙时立即失败。锁文件不删除。输入先收齐，锁内重读已发布文件，用 X 检查序号和变更，再用 X 重新打开新快照检查序号。
- 写入同目录新临时文件，完成同步后才替换。Linux 随后同步目录，Windows 使用 MoveFileExW 的替换和写穿选项。锁内下次写入清理中断残留，读取永远忽略临时副本。替换后同步失败、进程中断或未收到响应时先回读，不得盲目重放。实际断电持久性仍取决于文件系统与设备。
- 单进程一次请求。Windows Job 提交内存或 Linux RLIMIT_AS 上限 1 GiB，Linux 限两个 glibc 分配区，已有更低限制保留。变更 JSON 最多 2 MiB、库文件最多 2097192 字节、单次工具解码预算 8 MiB、工具体时限 30 秒。部署方另限同时启动的进程数、标准输入等待和磁盘配额。
