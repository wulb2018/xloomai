# X 宿主控制通道与文件版本

`x_control_host` 供可信的本地应用启动器使用。Windows 和 Linux 共用代码，依赖 serde_json、tempfile 和 getrandom。调用方选定 xhost 安装目录、允许的能力、镜像和存储目录。参数、工具名和换版路径不能直接接受网页或模型输入。这里不授予额外权限。

## 宿主进程

用 Client::start 同步启动，或用 launch 启动后逐次调用 ready(false)。激活后收到 ready 才可以调用。启动时限 14 秒，进度事件不续期。丢弃未就绪的客户端会终止启动。已就绪的实例先关闭输入，等待子进程退出，6 秒后仍未退出则请求终止并回收。

- query、tools 和 save 使用独立的字符串序号。每次发送后最多等 6 秒，query 给工具 5 秒。超时不证明调用没有生效，不能自动重试有副作用的请求。时限不包含启动进程和写入管道的阻塞时间。
- call 和 replace 接收调用方给出的数字编号。用 try_recv 取事件和回执，按编号配对。未收回的编号不能重新分配。宿主并发执行请求，发送顺序不保证完成顺序。
- 同步等待期间先到的异步回答和事件按到达顺序保留。迟到的同步回答不会成为另一个请求的结果。客户端由单个调用方持有，调用方负责持续读取队列，控制在途数量。

例如，构建[拾页](../../../examples/clippings/main.x)后，由启动器传入绝对路径 bin、镜像 image 和状态目录 state。正文检查、去重、修订号与归档都在 X 线内完成。

```rust
let mut child = x_control_host::Client::start(bin, &[
    "--state".into(), state, image,
])?;
let rows = child.query("clippings.ShelfBook", "browse", serde_json::json!({
    "query": "", "archived": false, "page": 0
}))?;
child.save()?;
```

## 文件版本

`revision::Snapshot` 用于有大小上限的私有文件。调用方保留同目录同主文件名的 .lock 和 .generation，不与其他文档共享。只支持受控目录和守约的写入方，不能阻止外部程序绕过锁改写文件。版本号用于识别更换，不用于授权。

1. open 在排他锁中读取文件与版本标记，执行只读回调，复核两者后才交付快照。缺失与空文件分开处理。
2. lock 尝试取得锁，同时报告快照是否仍有效。返回 false 时应放弃操作并重新读取。若只需要在原生操作期间持有锁，可用 into_file 取走锁文件。
3. 发布前调用 invalidate，在锁内更换版本标记。即使只换相关凭据、正文没有变化，旧窗口也会失效。持锁期间由应用自己的提供方发布正文。
4. confirm 消费本次核对机会，比较正文、版本和可选的同目录原件备份。确认失败时检查实际文件，不能推断正文未变。锁随 Guard 释放，调用方可持有到业务层确认完成。

桌面设置的内容、重建、同步警告和重启规则见 [Configuration 和 Editor](../../controller/README.md)。文件锁不提供跨存储事务，也不代表目录同步成功。
