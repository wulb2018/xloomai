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

## [A] L22 隔离辅助功能与关闭确认

2026-12-26 在上节私有挂载中另叠加 gir1.2-atspi-2.0 的 usr 目录。
使用独立 Xvfb、临时 HOME 和 XDG_RUNTIME_DIR、dbus-run-session，去掉
WAYLAND_DISPLAY、原会话总线与 AT_SPI_BUS_ADDRESS。启动真实 Notebook
示例，不传隐藏、剪贴板或托盘选项。确认辅助功能树只有一个应用且其进程属于
示例进程组，才可继续。窗口按标题定位，操作前用 AT-SPI 核对 ACTIVE。

- 两个 frame 分别名为“文本 · 一”和“文本 · 二”。每窗都有“正文”文本框、
  “清空”按钮、“编辑”菜单和“逐行预览”标签。正文同时提供 Text 与 EditableText。
- 通过 EditableText.set_text_contents 分别写入“一窗中文”和“二窗独立”。
  通过 Text.get_text 读回，活动第一窗执行清空后第二窗的控件文本不变。
  无焦点写入只证明控件可读，不能据此认定 X 已接收内容或建立未保存状态。
- 另起实例，在第一窗取得焦点后才写入。通过 Action 激活“关闭”菜单项，
  alert 含“放弃未保存的更改？”。选择 No 后两窗读回原文，重新激活第一窗，
  再次关闭并选择 Yes 后仅保留“文本 · 二”，正文仍为“二窗独立”。
  未验读屏软件实际发声或输入法候选词。

## L22 Windows 人工复验（2026-12-26）

用户在 c884217 的 WinForms Notebook 双窗中按操作单反馈全部正常。第一窗用
拼音选词输入“中国语言测试”，第二窗独立输入“第二个窗口”。Windows 讲述人
开启后，点击正文并用 Tab 切换能朗读正文和按钮。第一窗关闭时选择“否”保留
文字，再选“是”只关闭第一窗。讲述人已按步骤关闭。此反馈仅覆盖 Windows，
Linux 实际输入法选词和读屏发声仍待验。

## [A] L23 GTK 文件拖放、弹窗和无门户

同一隔离条件下直接加载 web.py 的 Page，保留 WebKit 沙箱，显示窗口仅在
独立 Xvfb 内。使用本地 index.html 与 bridge.js。全部鼠标事件只发往该虚拟显示。

- 自建 GTK 拖动源只提供 text/uri-list 和不存在的合成文件 URI。用 XTest 在
  按住左键期间移动再释放。先拖入允许接收的 GTK 对照窗，观察到 begin、
  数据请求、对照接收、end。再拖入加载完成的 WebKit，观察到 begin、
  failed、end。没有数据请求、WebView 拖放或接收回调，原页未关闭或跳转。
- 临时 page.js 在按钮点击时调用 window.open 打开同页新窗。XTest 点击后
  isTrusted 为真，返回 null，仅一个可见 GTK 顶层窗。原页仍在。
  在该活动窗按提供方接口单独调用 pick，私有会话无门户，返回 no_portal，
  无文件描述符。未模拟已安装门户的允许、取消和撤权，也未测试实体桌面拖放。

## 2026-12-27　L23 文件残留复核

Ubuntu Wayland 用户确认选择与取消、中文回显和退出正常，拖入 sum
被拒绝，未见页面跳转或路径插入。另在 WSL 私有网络、PID、临时 HOME、
tmpfs 与 Xvfb 中启用 WebKit 沙箱，观察程序代收孤儿。等两个网页进程
就绪后分别强退 pages 或 web.py。正常、强退宿主、强退提供方、重开
四轮宿主退出码依次为 0、-9、1、0。首次观察到无后代分别在退出后
约 0、100、0、0 ms，1 秒后仍为空。

每轮有 4 份 .flatpak/webkit-*/bwrapinfo.json（157 至 158 字节，子进程号
和命名空间编号），另见 Mesa、dconf 和测试环境 Xauthority 文件。
对新增文件检索临时页面合成标记的 UTF-8 和 UTF-16LE 均未命中。
未独立确认该标记送达，也未排除其他编码和缓存。私有环境退出后释放。
真实 Wayland 强退、用户配置目录零残留均未据此验收。

### 补验两窗交付、同轮关闭与无桌面

80a0776 复用未变的 Pages 和 WebKitGTK 提供方。在临时副本对
evaluate_javascript 提交后增加观测，核对 X 返回的合成文本与初始输入相同，
仅写文档编号。两个强退场景均见 1、2 两窗交付，未核实最终绘制。
宿主、提供方强退分别在约 800、0 ms 首次观察到无后代，1 秒后仍为空。
新增文件未检出两种编码的合成标记，文件分类与前轮相符。
时间为 100 ms 间隔采样的估计，不能作为退出时限保证。

另在两窗都交付后，同一个 GLib 空闲回调中对两个 Page 调用 close，
按创建顺序和相反顺序各 3 次。6 轮各记录两次关闭、宿主退出 0、
观察进程代收后无后代。GTK 在主循环中串行执行，不代表两个线程同时操作 GTK。
取消 DISPLAY 和 WAYLAND_DISPLAY 后单独启动正式 web.py，
输入空对象返回 no_desktop，进程退出 2。
