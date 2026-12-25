# R13 授权环境

[Environment@1](../../spec/std.md#192授权环境) 的信息由嵌入者在启动时按应用选取。授权一次交付一份不可变的值。没有默认读取宿主命令行、完整环境、主机名、已知目录或系统版本的操作。宿主选择操作系统版本文字时不得附带用户信息。目录只是原始路径，没有读写权，接口不创建目录。

```rust
let env = x_runtime::Environment {
    startup: Some(x_runtime::Startup {
        args: vec!["report".into(), "".into()],
        cwd: std::env::current_dir()?,
    }),
    variables: vec![("APP_MODE".into(), Some("local".into())), ("APP_TAG".into(), None)],
    directories: vec![("temp".into(), Some(std::env::temp_dir()))],
    version: None,
};
runtime.allow_environment("startup_info.Startup", "env", env, wait)?;
```

- startup 为 None 时拒绝 snapshot，version 为 None 时拒绝 version。变量和目录未列出即拒绝，列出但值为 None 表示已授权且缺失。变量请求保留拼写、重复和顺序。未获准的混合请求整体拒绝，不枚举其他项。系统字符串在 Linux 逐字节传递，Windows 按 UTF-16 传递。Windows 键使用 CompareStringOrdinal 忽略大小写。空键、等号、零和平台错配均无效。重复授权键会在安装前被拒绝。
- 使用 revoke_local 收回，LocalDrain::wait 确认在途调用退出。按实例、线名和依赖键分开登记。resource_snapshot().environments 仅含计数。已经交付的字符串无法追回。
- 对某次程序放行单独调用 `Runtime::allow_program_with_environment(strand, key, path, variables, wait)`。variables 是一组原始名称和值。仅对启动该程序的 Command 清空继承项、设置给定变量，不改宿主进程，也不读取其他线的快照。拒绝重复或非法名字、含零的值和 [程序规则](../../spec/fs.md) 过滤的名称。空表即不传继承变量。旧 Allow::Program 仍过滤后继承。两种方式都不能隔离一个拥有宿主系统权限的原生程序。

双端用本地 X 镜像检查空请求、重复项、大小写、未授权混合请求、缺失与空值、目录和版本。Windows 未配对代理单元 55296、WSL 字节 FF 均原样返回。换成空授权后旧值不可查，撤回计数归零。另以合成环境启动子进程，子进程读取 chosen，未收到 HOST_ONLY，宿主仍为 original。
