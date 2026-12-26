# std.gui.Native@1 原生桌面

在仓库根目录先运行 `cargo build --workspace`、`target/debug/x build spec/examples/notebook.x --offline --out target/notebook` 和 `cargo build -p x_agent --example notebook`。示例只加载自己构建的可信镜像，启动两个独立的编辑窗口。只在获准交互的桌面去掉 `--hidden-check`。隐藏模式让应用取四轮事件后撤权。

## Windows x64

使用系统 .NET Framework 和 WinForms。在 PowerShell 运行

```powershell
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /target:winexe /out:target\x-desktop.exe /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.Web.Extensions.dll /codepage:65001 runtime\core\desktop\Native.cs
target/debug/examples/notebook.exe target/notebook/notebook.Notebook.xs target/x-desktop.exe --hidden-check
```

## Linux

使用 /usr/bin/python3、PyGObject、GTK 3 和对应的 GI 类型库。请在 Linux 文件系统保留提供方的执行位。无显示或 GTK 不可用时报告 no_desktop。可在 Xvfb 里单独复查 X11。

```sh
target/debug/examples/notebook target/notebook/notebook.Notebook.xs runtime/core/desktop/native.py --hidden-check
```

## 宿主边界

宿主通过 Runtime::allow_gui 指定调用方、依赖键和受信任的可执行文件绝对路径。宿主须保护提供方及其依赖，不能让应用选择或替换。首次调用启动独立进程，私有管道按行传 JSON。主线程运行控件消息循环，读线程只调度请求。单授权绑定首次使用的实例，换实例需要撤权重授。退出前调用 disallow 并等待排空。

每个授权最多 16 窗，每帧 128 控件，每窗最多缓存 256 个事件。按窗口轮转，一次交付一条，取消交付时保留待取事件。溢出或平台错误后应停止当前循环、撤销并核实状态，避免重放副作用。选区按标量，Windows 在 LF 与 CRLF、UTF-16 与标量之间转换。

默认示例允许前台确认关闭。剪贴板和托盘分别需显式传 --clipboard 和 --tray。隐藏模式禁止托盘、通知和交互效果。通知文案来自宿主，Windows 依赖托盘，Linux 依赖桌面通知服务。快捷键只在窗口内处理。GTK 沿用系统主题。原生桌面进程与辅助技术处在本机桌面信任边界内，X11 选择机制和其他桌面程序之间没有隔离保证。

开发复核涵盖 Windows 隐藏控件、WSL 隔离 X11、Wayland 隐藏双窗和无显示退化。中文替换在两端控件直接执行。实体多屏、实际输入法候选、读屏、系统托盘与通知、交互确认和剪贴板仍需专用桌面验收。
