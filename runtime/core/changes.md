# 观察一层目录

按 [std.os.Changes@1](../../spec/std.md) 绑定 [monitor.x](../../spec/examples/monitor.x) 的 feed 键。用受信本机目录创建独立的只读授权。

```rust
let root = x_files::objects::Root::directory(&path, Default::default())?;
rt.allow_changes("monitor.Monitor", "feed", root, wait)?;
```

观察只覆盖指定目录一层。Linux 以固定的目录描述符建立 inotify，Windows 使用独立的异步目录句柄和 ReadDirectoryChangesW。首次枚举前已经监听。等待时每隔至多 10 毫秒重新尝试读取并检查停止与身份，系统调用本身的耗时另计。通知时间取出队到宿主的单调时刻。操作系统可合并通知，不能从条数推断写入次数。原始路径和文件内容不会随提示返回。

观察占用 Readers 的资源配额。改名替换或无法复核时不改看新的目录。容量为 1 到 4096，底层丢失和本地溢出均要求重扫。成功交付完整快照才解除溢出。快照在枚举开始前确定序号，枚举期间未涵盖的提示留在队列中。取消交付不消费队首。关闭、换代或收回时结束旧观察，Windows 等待在途异步请求实际结束后再释放缓冲区。

沿用[文件与目录](objects.md)的可见名称、容量和受信根限制。观察不是磁盘事务，无法检测两次身份核验之间已换回且系统未通知的瞬时替换。离线 [changes.x](../../spec/examples/changes.x) 只消费快照或提示，无需系统路径或授权。
