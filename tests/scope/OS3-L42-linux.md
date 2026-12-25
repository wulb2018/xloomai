# L42 · 独立复核 147 和 150 的错误缺口

由 A 按 [147](../../tools/os0/PROCESS.md) 的方式复跑，在 rustc 路径前加 `--extended`。两次新建临时目录，模拟环境，相同才输出。默认模式仍复现 147。对照 [Windows](../../tools/os0/stream-windows.json)、[WSL](../../tools/os0/stream-linux.json)。

- 父端关读后再发令，子端在同一次失败写入的 io::Error 取 BrokenPipe 和原码。分别为 win32 232、errno 32。不存在的绝对文件启动失败为 NotFound，分别为 win32 2、errno 2。比较 150 的类别及旧记录中未采集原码的事实，严禁据码补写历史快照。
- 自有程序仅用 args_os，比较带空格、未配对高低代理单元或无效 UTF-8 的原始参数，要求不可转文本且子进程退出 0。核对返回单元及 try_wait、wait、重复 wait。保持 147 的 100 ms 主动终止样本、3 秒轮询预算及异常时回收。
- 剥离新增字段后与 147 的全部 samples 比较，原始输出未改。尚未验证任意工具参数解析、进程树、真实终端与独立 Linux。
