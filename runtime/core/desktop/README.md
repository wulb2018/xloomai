# R41 窗口线程与退出先验

在工作树根执行 `python -B runtime/core/desktop/probe.py`。WSL 用 python3。仅在本机桌面会话执行。父进程限时 12 秒，超时退出 1，不能据此确认正常排空。无可用输入桌面、无本地 X11 显示或缺指定系统库时返回 library / no_desktop，进程退出 2。Linux 不连接远程显示，不回退 WebView 或其他桌面。

沿用 [174 的回调排空条件](../../../tools/abi/LIFETIME.md)。每一代有独立线程和停止信号。旧代响应第一条真实窗口消息时在屏障登记进入。管理线程停止接纳两次，确认旧线程尚未退出，在屏障仍关闭时打开新代。新代在回调内请求停止，由管理线程等待退出。旧代收到放行信号后才返回。两代都再投递一条原生事件并拒绝交付，在所属线程销毁窗口，由管理线程 join。仅看到停止请求或在途归零不能复用旧代资源。

2026-12-25 实测 Windows x64 使用隐藏 STATIC 窗口、PostMessageW 和 PeekMessageW，核对系统返回的窗口线程。WSL x86_64 使用本地 X11 未映射窗口，在使用 Xlib 前启用线程支持，收取 PropertyNotify。两端两代依次报告 returned、rejected、destroyed、joined。WSL 运行 `env -u DISPLAY -u WAYLAND_DISPLAY python3 -B runtime/core/desktop/probe.py` 返回 no_desktop，退出 2。

这是隐藏窗口与消息处理线程的独立先验。未将 Python 加入宿主依赖，未注册 Desktop@1。真正的 X 接入、预览帧、可见呈现、输入法、读屏与原生 Wayland 表面留给 GUI 阶段。
