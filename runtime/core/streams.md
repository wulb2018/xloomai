# Console 和 Clock 的宿主绑定

对应 [标准库第 21 节](../../spec/std.md) 和 [console.x](../../spec/examples/console.x)。用 x lower 提取两个接口及引用类型，分别核对 system-console.xir 和 system-clock.xir。两者独立授权，在虚拟运行时使用替身。没有隐式标准流、控制管道和本地时区。首次调用固定实际线实例，换代后需重新授予。

嵌入者为每个流交入独占的同步 File，未授权的字段为 None。不要共用同一个打开文件描述或把宿主控制通道交给不可信的线。示例使用专门的临时文件作为输出。

```rust,ignore
let name = "console.Console";
let wait = std::time::Duration::from_secs(5);
rt.allow_console(name, "console", x_runtime::Console {
    output: Some(std::fs::File::create_new(temp_output)?),
    ..Default::default()
}, wait)?;
rt.allow_clock(name, "clock", Vec::new(), wait)?;
```

逐端点串行，跨授权的终端输入操作保守互斥，忙时拒绝。颜色未明确授权，始终报告 false。未缓冲的 File 刷新不承诺落盘。Linux 使用短时 poll 和临时非阻塞标志，Windows 使用专用线程和 CancelSynchronousIo。恢复设置失败时停用本组流。撤销后等待 LocalDrain，不能根据超时推断已释放。输入即使关闭回显也可能经调用方返回，宿主不应记录敏感数据。

Clock 使用授权代内的单调源和绝对截止。zone 只查嵌入者明确给出的 Zone 表，起止和转换时刻为 Unix 纳秒，偏移单位为分钟。要求覆盖指定公历年和两端 1439 分钟，范围受 I64 纳秒限制。不内置完整时区库。

实测用临时 X 调用方扩展 console.x。两端重定向只得到 X 和换行、二进制和后续 EOF 分开，诊断未授权被拒。读取、写满的管道、30 秒截止均在撤权后排空。WSL 伪终端验证 raw 和 hidden 正常读及取消恢复。Windows 独立隐藏控制台撤权前后模式分别为 503→499→503 和 503→496→503。未测试物理键盘、强制恢复失败和跨休眠精度。
