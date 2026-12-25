# 目录观察授权

从仓库根运行 cargo build --workspace 和 python -B runtime/core/native/watch.py。Windows 使用 MSVC x64 开发环境，Linux 使用 python3、cc、ar 和 binutils。示例只在临时目录生成工件和数据。X12 的[提供方与 X 解码器](../../../../spec/abi-examples/watch/README.md)保持原样。

## 信任与权限

延用 [X09 受信安装和独立批准](../dynamic.md)。普通动态绑定仍拒绝额外依赖。仅在显式指定 --directory-scope 时允许 trusted、directory.observe 和 x_directory_scope_v1 约定的本机库。运行时仍检查计划和工件摘要、隔离模式和权限。受信系统环境提供 kernel32.dll 或 libc.so.6、ld-linux-x86-64.so.2，按平台锁定导入名，不锁操作系统补丁级别。宿主必须审计库、加载环境与依赖，本模式不隔离不可信代码。示例只自行批准在受控树里刚构建的工件。

宿主对一个明确的绝对目录调用 Binding::directory_adapter，再以 allow_native 指定调用方和依赖键。目录是这份原生授权的组成部分，不从其他文件夹授权推断。普通 adapter 不接受该权限。受信宿主负责选择目录及可信父路径，拒绝末级链接或重解析点。借用按本次授权代重新登记，Windows 用独立重叠 I/O 句柄，与保留句柄核对卷号和 128 位 ID。Linux 从原 fd 复制，经 /proc/self/fd 观察原对象。替换同名根时两端分别拒绝和继续观察原对象。

每次只在同步调用线程内安装借用，返回时先清空线程局部槽，再释放句柄和库。撤权通过手动重置事件或 eventfd 通知，等待提供方完成后归还在途登记。超时不等于排空。X 仅得到有界提示，不能把它当成完整日志或路径授权。需要持续观察时必须处理间隙和重扫。

## 实测

双端真实 X 工具 once，零等待返回 timeout，30001 毫秒返回 -1。新增 alpha，改名为 beta，删除 beta。Windows 保留 UTF-16 单元，Linux 保留原始字节和改名 cookie。等待 30000 毫秒期间撤权，调用取消，排空后 native 四项均为零。未强制触发内核通知溢出或测试网络文件系统。
