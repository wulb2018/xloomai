# 单批目录变化提示

在已获准的目录中等待一次直接子项变化。X 调用 `Watch.once(timeout_ms: 2500)` 只给毫秒数。目录、取消对象和原生地址都不能由 X 指定。每次重新建立观察，调用之间、建立前、超时或取消期间可能漏报。通知只用来让已有目录快照失效。需要完整状态时重新枚举，不能用收不到通知证明文件未变。

## 构建

从此目录运行，`TARGET` 换为 `x86_64-pc-windows-msvc` 或 `x86_64-unknown-linux-gnu`。`OUT` 用本次独占的新目录。把生成器的 `--x` 参数换成已构建的 x 可执行文件绝对路径。

```text
x check .
x build . --offline --out images
python -B ../../../runtime/core/native/generate.py watch.json --x PATH_TO_X --module watch --target TARGET --header watch.h --out OUT
x abi watch.json --target TARGET --emit c-header > OUT/watch.h
x abi watch.json --target TARGET --emit x
```

重定向使用 UTF-8。最后一条与 [api.x](api.x) 除目标注释外相同。Windows 用 MSVC x64 的 `/std:c11 /W4 /WX /I OUT` 编译 watch-windows.c，Linux 用 `cc -std=c11 -Wall -Wextra -Werror -I OUT` 编译 watch-linux.c。与 OUT 下的 adapter.c、实现 [scope.h](scope.h) 的宿主桥一起链接。静态调用参见 [生成器示例](../../../runtime/core/native/README.md)，工具所属线为 `watch.Watch`、依赖键为 `api`。只绑定由同一份声明生成的适配器。

## 宿主约定

- `x_watch_current` 由可信适配器按本次调用查授权，成功返回非零。拒绝时返回零。绑定须匹配实例、目录键和代，借用直到函数退出。禁用进程级默认目录、环境变量回退和全局可改的当前授权。即使同一个线程连续调用也须重新核权。真实授权、动态装载和撤权传递见 [R12 集成](../../../runtime/core/native/watch/README.md)，现有通用生成器本身不提供该函数。
- Windows 传本次专用、带 FILE_LIST_DIRECTORY 和 FILE_FLAG_BACKUP_SEMANTICS、FILE_FLAG_OVERLAPPED 的目录句柄及手动重置取消事件。超时和取消只取消本次 OVERLAPPED，等系统完成后才归还缓冲和借用。时限只约束等待通知，不能用来证明清理完成。
- Linux 传仍打开的目录 fd 和可轮询的专用取消 fd。经 `/proc/self/fd` 锚定原对象，缺少 procfs 时保留错误。取消 fd 就绪优先，观察端不消费信号。两端都由宿主关闭借入对象。
- `-1` 表示输出地址为空或等待超过 30000 毫秒，`-2` 表示未取得作用域。非零返回不读取输出。成功时平台 1 为 Windows，2 为 Linux。状态 0 使用最多 4096 字节的小端记录，1 超时，2 重扫，3 取消，4 系统失败（分别保留 Win32 或 errno）。零毫秒只检查当前就绪情况。
- [X 解码器](watch.x) 保留 UTF-16 单元和原始字节。改名的旧名和新名各是一项，Linux 非零 cookie 仅供同一观察期关联。不可猜补缺失的另一半。溢出、根失效提示、截断或无法解释的记录使整批作废。观察结果不授予任何后续路径访问权限。

## 新增普通函数需要改哪些文件

1. 在包的 JSON 声明中列出 C 符号、参数模式和返回约定。两目标分别生成头、X 声明和适配器，检查布局，更新 api.x。
2. 在两端的 C 提供方实现符号，X 包封装值类型、错误与所需效应。沿用已有授权语义时复用宿主桥。若需要新权限或跨调用资源，先补充宿主契约。
3. 重建并审核库、符号清单、绑定请求及部署授权，按[动态绑定说明](../../../runtime/core/native/dynamic.md)复验。补充示例和测试范围。不需要给编译器、XIR 或 Rust 宿主分派器增加逐函数分支。
