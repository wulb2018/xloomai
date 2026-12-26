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

## [A] L22–23 · WSL 临时 GTK 3 类型库复核

2026-12-26，基线 44a26fd。系统已有 libgtk-3-0t64 3.24.52、Xvfb、xauth 和
WSLg Wayland。只将 Ubuntu 26.04 对应版本的 gir1.2-gtk-3.0、atk、freedesktop、
gdkpixbuf、harfbuzz 和 pango 类型库解包到工作树 target 下。保留原有类型库，
复制后补齐缺项。只在独立的私有挂载命名空间中将合并目录只读绑定到
/usr/lib/x86_64-linux-gnu/girepository-1.0，退出后确认原环境不变。

- 在该环境执行 `xvfb-run -a python3 -B tools/os5/native.py`。无显示时 no_desktop，
  X11（Xvfb）和 Wayland（WSLg）各返回 two_windows_drained。
- 用上节 pages 产物，分别指定 GDK_BACKEND=x11（Xvfb）与 wayland（不传 DISPLAY）。
  两端 web.open 退出码 1，均返回 library、no_engine、raw absent、retry no。
- 离开该环境后执行 `python3 -B tools/os5/native.py --expect-missing-gtk`，
  三项均为 no_desktop。仍缺真实输入法选词、读屏及 WebKit 页面交互验收。

## [A] L23 · 2026-12-26 WebKitGTK 2.52.6 双窗

基线 3a748d3。在 WSL 构建副本按 [WEB.md](../../runtime/core/desktop/WEB.md)
构建 pages 示例及镜像。用 Ubuntu 软件索引核对 gir1.2-webkit2-4.1 及依赖，
本机共 76 包。只解包到 target/L23-web/deps，不安装。用私有挂载和断网命名空间
运行下列步骤。保留 WSLg 的 WAYLAND_DISPLAY 与 XDG_RUNTIME_DIR，WebKit 沙箱开启。

```sh
# unshare --mount --net --propagation private bash 内
set -eu
mount -t overlay overlay -o "lowerdir=$PWD/target/L23-web/deps/usr:/usr" /usr
export HOME=$(mktemp -d)
export XDG_CACHE_HOME="$HOME/cache" XDG_CONFIG_HOME="$HOME/config" XDG_DATA_HOME="$HOME/data"
unset DBUS_SESSION_BUS_ADDRESS
set -- target/debug/examples/pages target/L23-pages/pages.Pages.xs runtime/core/desktop/web.py spec/examples/pages --hidden-check
timeout 55 dbus-run-session -- xvfb-run -a env GDK_BACKEND=x11 "$@"
timeout 55 dbus-run-session -- env -u DISPLAY GDK_BACKEND=wayland "$@"
```

原版两次均返回 0。再对临时页面及提供方副本复核，副本仅记录 open、pick、
deliver 的操作名及合成回显，关闭时记录窗口号。不要记录桥密钥和文件标识。

1. 替换临时 page.js，使用 window.xloom.document，向页面添加指向 index.html
   的 iframe 并尝试 window.open 同页。每代先各发一个错窗和多字段请求，
   再发正常编号 1 和同号重复。正常 submit 内容为“中文-窗号-代号-编号”。
2. 收到左窗第 1 代正确答复后刷新。右窗收到正确答复后依次请求 2、3。
   两端各两次 open、五次 deliver、零次 pick。左窗两代各一次，右窗一代三次。
3. 再跑一次，在左窗第 2 代交付后通过 GLib.idle_add 调用该页 close，右窗
   后续请求间隔 400 ms。两端均观察到左窗关闭后右窗三次交付，最后右窗关闭。
   不固定两窗加载顺序。检查的是提供方交付和后续请求，不断言最后一帧显示。

没有观测到额外桥答复。未据此判定原生弹窗可见性、真实文件拖放、系统选择或取消。
