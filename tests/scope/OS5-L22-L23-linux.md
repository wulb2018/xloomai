# 离线桌面和浏览器策略

基线 c73e0a2。构建工作区后运行 `python -B tools/os5/desktop.py`，WSL 用 python3。
以指定系统目录为限，每个库在独立子进程检查入口，不启动输入法、读屏或门户。
显示会话和门户探测沿用 [L41](OS5-L41-linux.md)。

- Windows System32 可加载 user32、imm32、UIAutomationCore、oleacc，指定入口齐全。
  该目录未加载 WebView2Loader.dll，不推断应用私有加载器或 Edge 运行时缺失。
- WSL x86_64 指定目录可加载 GTK3、X11、Wayland、AT-SPI、IBus，指定入口齐全。
  GTK4、WebKitGTK 4.1 和 6.0 不可加载。没有修改系统依赖。
- 去掉显示与会话总线变量运行真实 X 方法。两端 editor 与 pages 均为 true。
  预编辑 zhong 不进正文，提交中𠀀后光标为两个标量，重复消息忽略。
  子框架、外部来源、未获选取许可和未知 drop 操作均拒绝。双窗交错请求，
  关闭第一窗拒迟到回复，刷新后拒旧消息，第二窗拒跨窗回复且只接受一次本窗答复。

仅验证库入口和 X 合同。待 R22 原生桌面、中文选词与读屏，R23 系统控件、
实际 iframe、弹窗、拖放、门户拒绝、并发关窗与无桌面降级。

## 同步 0f82b27 后的 R22 联调

先 `cargo build --offline -p x_agent --example notebook`，再 `python -B tools/os5/native.py`。
按 [R22](../../runtime/core/desktop/GUI.md) 编译受信提供方，只用 --hidden-check。
Windows WinForms 双窗、事件循环和撤权成功。WSL 默认正向运行在 X11 报 no_desktop。
系统 /usr/bin/python3 -I 能导入 gi，但 Gtk 3 命名空间不可用。
`python3 -B tools/os5/native.py --expect-missing-gtk` 单独验证这个前提，
再分别运行无显示、X11、Wayland，三次 gui.open 均明确返回 no_desktop。
这三项只证明缺库时拒绝。待系统提供 GTK 3 GI 类型库后不带该参数重新验收。

## L23 实际嵌入程序的拒绝路径

WSL 在仓库根目录执行以下命令，先隔离显示变量，再保留 WSLg 环境。

```sh
cargo build -p x_agent --example pages --offline
target/debug/x build spec/examples/pages --offline --out target/L23-pages
set -- target/debug/examples/pages target/L23-pages/pages.Pages.xs runtime/core/desktop/web.py spec/examples/pages --hidden-check
env -u DISPLAY -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS "$@"
"$@"
```

web.open 依次报告 no_desktop 和 no_engine。待 GTK 3 与 WebKitGTK 4.1 可用后
复跑第二条调用。仍待验证真正浏览器中的弹窗、拖放、刷新、并发关窗和门户交互。
