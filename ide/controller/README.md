# X29　IDE 设置主控

`x build ide/controller --offline --out target/controller-images` 生成 controller.Configuration。将 home 只读绑定到认证用户的设置目录，仅读取 settings.json。测试请用临时目录，不要传入个人配置。这个包没有网络、进程、凭据和写权限，单独编译时也不授予 xide.Studio 联网范围。

1. 打开设置或重载时调用 load。fresh 表示没有文件，loaded 表示格式有效，damaged 返回离线空选择并禁用旧代。过大、不可读或放行了写权限均报错。页面只收 View。读取上限 1 MiB。
2. 兼容 UTF-8 BOM 和只有 selected、profiles 的旧文件，可选 voice、pause、custom、efforts 按旧桌面规则补全。模型列表首项生效。停顿 0、3、5、8 秒有效，其余非负整数回到 5 秒。重复键、重复自定义编号、缺失已选模型、未知字段和无效类型都进入恢复状态，不写回原件。未来配置扩展需同步版本。
3. 可信主控按当前窗口实例和页面的 revision 调 route(expected, voice)。文件字节有变就作废，恢复相同内容也要重新 load。换实例时还要更换页面通道，序号不能跨实例使用。离线返回 none。route 只给可信设置桥，不能暴露给模型或应用预览。
4. 调用方仍需用 [xide.Settings](../x/model.x) 的 providers、listeners、policy 验证选择，用宿主核验自定义地址、凭据绑定与授权。这里不会通过配置签发权限。核对后文件仍可能被替换，提交时还需排他锁和再次核对。

原桌面启动器仍使用 [bridge.rs](../desktop/src/bridge.rs) 的读取和写入路径。该组件已用真实 xhost 独立验证，尚未切换默认入口。配置写入、备份和凭据更新另行接入。
