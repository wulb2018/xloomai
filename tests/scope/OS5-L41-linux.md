# L41 · 本机桌面先验

Windows 工作树运行 `python -B tools/os0/desktop.py`，WSL 用 python3。另跑 `env -u DISPLAY -u WAYLAND_DISPLAY -u DBUS_SESSION_BUS_ADDRESS python3 -B tools/os0/desktop.py`。各原生探测进程上限 5 秒。A 分别复核三份记录。

- [Windows](../../tools/os0/desktop-win.json) 输入桌面可用，创建 16×16 STATIC 隐藏弹窗，检查有效性、不可见并销毁。
- [WSL](../../tools/os0/desktop-linux.json) GTK 3 运行库可加载，但无对应 pkg-config 条目。指定系统路径未找到 GTK 4 和 WebKit 4.1/6.0。X11 在本地会话创建、同步并销毁未映射窗口，Wayland 与合成器完成一次往返。总线响应，portal.Desktop 没有名称持有者。只查 NameHasOwner，不拉起门户，未断言未安装。
- [模拟无桌面](../../tools/os0/desktop-headless.json) 不连接显示、不创建窗口，保留运行库探测。无显示应允许命令行运行，调用窗口时报告缺桌面。无门户不能静默改用更高权限。

仅检查本机可用性。未验证原生 Linux、实际呈现、Wayland 表面、输入、读屏、浏览控件或产品降级。
