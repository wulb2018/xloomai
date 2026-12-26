# 仅在已核实的会话中调用一次

## 将本机启动上下文绑定到审批（213）

由可信宿主在准备审批及每次连接前分别调用 `StdioContext::capture()`。旧入口和新入口在 process.rs 共用同一份继承名单。Windows 41 个名称，Linux 另有四个小写代理变量。只传存在的项，空值仍然存在。下例按原桌面顺序向宿主的本地摘要器逐段输入，避免泄漏原始值。

```rust
let ctx = x_mcp::StdioContext::capture()?;
digest.update(ctx.cwd().as_os_str().as_encoded_bytes());
for (name, value) in ctx.variables() {
    digest.update(&[0]);
    digest.update(name.as_bytes());
    if let Some(v) = value {
        digest.update(b"=");
        digest.update(v.as_encoded_bytes());
    }
}
// 只把摘要纳入本机审批目标。另行锁定和比对可执行文件、配置、参数和请求方。
if digest.finish() != approved_environment { return deny() }
let server = x_mcp::Server::start_with_context(&config, binding, &ctx, limit)?;
drop(ctx);
```

传入刚参与核对的同一份快照。进程创建时清空默认继承，设置该快照的工作目录和原生变量值。此后父进程修改环境或切换目录不改变这次启动。捕获是依次读取，不提供跨进程或并发修改的原子事务。宿主应避免在捕获时并发修改进程环境。目录以路径指定，不能替代文件身份锁或防止同名替换。原生编码只在同平台和兼容工具链下比较，不做有损文本转换。

只接受绝对路径的 stdio，Windows 还要求盘符路径及 .exe 后缀，显式 env 必须为空。宿主仍要判断本地磁盘、程序可信性、参数、目录和凭据策略。新入口不解析 PATH，不创建 HTTP 连接，不因失败改走旧入口。旧 start 和 start_bound 仍按原规则处理显式覆盖。快照包含敏感数据，不提供 Debug 或序列化。不要打印、保存、放入模型上下文或发送原始值。释放快照不承诺清零内存或回收子程序自己的副本。

## 会话核验（206）

旧的 Server::tools 和 Server::call 继续使用原策略，包括旧 HTTP 的过期恢复。严格入口使用专用连接。宿主先认证对方并批准启动、访问目标、元数据查询和清理。这里没有增加网络放行，也不会把远端的只读注解当成权限。

## 身份与边界

- start_bound 的 Binding 由可信配置库分配。target 区分实际目标，configuration 随配置、凭据、运行参数、环境或策略更换而变化。两个编号都不是凭据。普通 start 分配本进程临时编号，不能直接持久化为授权。session 是本进程唯一的会话代，table 仅在对应 session 内比较。进程重启后必须重新认证。快照不可由外部构造，不能跨 Server 交付。
- stdio 固定本次子进程的管道。子进程转交给谁、程序路径和软件来源由宿主验证。HTTP 仅核对未跳转的数字回环目标和非空旧协议会话，逐次新建 TCP，不能证明端口背后的进程身份。域名、代理、无会话 HTTP、初始化跳转、歧义会话头均不用于核验。HTTP 仅接受单个 JSON 答复或单流事件，不回答反向请求，不接续断开的 SSE。无法另外认证端点时拒绝授权。
- 每次读取所有页，最多 100 页，累计声明及游标预算 32 MiB。拒绝重复名称、无法解析的声明、缺少对象参数模式、重复游标、缺页和超限。声明字节是解析后完整 JSON 的重新编码，包括扩展字段，不能用于校验原始报文签名。远端声明属于不可信输入，不写日志。快照不拼入本地参数、环境、请求头、令牌或密钥。
- 通知在接收时使旧表失效。核验再次读取全表，在入队或写出前复查已观察到的代。服务端在最后检查后自行换实现、隐瞒变化或重复执行，客户端无法排除。要求服务端原子比较执行或恰好一次语义的操作必须拒绝。

## 对接 scoped::connector

以下为宿主侧接线示意。x_mcp 不依赖 runtime/core。每个 Adapter 只服务一次审批，持有不可变候选快照，另存一份同代执行快照。不能仅凭名称从全局缓存取最新快照。

```rust
let server = Server::start_bound(&config, Binding { target, configuration }, limit)?;
let candidate = server.snapshot(name, limit)?;
let dispatch_ticket = server.snapshot(name, limit)?;
if candidate != dispatch_ticket { return deny() }
let ticket = Mutex::new(Some(dispatch_ticket));

// Connector::inspect(name, arguments) 每次重新认证、复核参数风险和宿主策略
if name != candidate.name() || server.snapshot(name, limit)? != candidate {
    return deny()
}
let expected = Tool {
    server: authenticated_public_id,
    credential_generation: credential_epoch,
    target: verified_target_and_config_id,
    transport: match candidate.transport() {
        Transport::Stdio => "stdio", Transport::Http => "http",
    },
    name: candidate.name(), declaration: candidate.declaration(),
    verified: authenticated, sensitive: host_classifies_sensitive(arguments),
};

// Connector::dispatch(expected, arguments, cancelled) 逐字段比对 inspect 的输出
if cancelled() || !matches_current_policy_and_tool(expected, arguments) { return deny() }
let once = ticket.lock().unwrap().take().ok_or_else(denied)?;
let result = server.call_once(once, arguments.clone(), remaining);
```

宿主将配置代绑定到公开目标标识，并独立检查 credential_generation。对比完整 Tool 和本次请求参数，拒绝任何变化。调度器在独立线程执行阻塞调用，持有取消回调的线程轮询完成通道，取消时调用同一 Server 的 abort，再等待调用线程退出并丢弃专用 Server。不要跨线程传递没有 Sync 的回调。abort 关闭整个连接，子进程沿用原宽限清理，不能保证远端撤销。正常结束用 stop 或释放。不要在这一连接上混用可续期调用。

NotSent 表示本次未发 tools/call，可能已发 tools/list。MayHaveRun 表示已进入写出或入队阶段，结果不确定。两种失败都不自动重试。成功返回原始 result，仍须检查 isError、内容和输出范围。

## 在 dispatch 返回前核对本机子进程回收（207）

`stop()` 和 `abort()` 仍立即发出关闭请求。若必须核实本机进程结束，在取消时或正常使用专用连接结束时取凭据。已有停止请求可再次取凭据。每次启动的 Server 都有独立状态。

```rust
let ticket = server.abort_and_reap();
let reply = worker.join();  // 独立处理 RPC 结果，不能代替服务端回收
match ticket.wait(remaining) {
    ReapStatus::Pending => keep_cleaning(ticket),
    ReapStatus::Reaped(status) => record_exit(status),
    ReapStatus::Uncertain => mark_unverified(),
}
```

凭据可克隆，多方等待互不消耗。传 Duration::ZERO 只取当前状态。Server 释放后仍能查询。简写 `server.stop_and_wait(limit)` 使用同一取消路径。调用者的超时只结束本次等待，既不终止后台检查也不重启两秒宽限。需要同步排空时，在 dispatch 内等到终态，调用方取消回调与调用线程的 join 仍由宿主管理。若业务时限先到，必须保留凭据和清理中标志。仅有 Book::drain 返回不能证明外部进程结束。

Reaped 要求主进程 wait 或 try_wait 得到真实 ExitStatus、受管组查空、读标准输出和标准错误及写标准输入的三个线程均成功 join。退出码非零也可能已回收。Windows 查询本 Job 的 ActiveProcesses，Linux 在组长回收后只用信号 0 确认原进程组已不存在。脱离进程组、加入 Job 前启动的后代和服务委托的外部工作均不在证明范围。管道线程退出也不保证远端已经撤销工具副作用。

主进程等待失败或耗尽内部时限、查询失败、工作线程异常或后台观察超过约 10 秒都不能确认回收，返回终态 Uncertain。HTTP 的取消只关闭本地连接，始终返回 Uncertain。不要据此重发调用或自动授予新权限。
