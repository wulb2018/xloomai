# L44、L13 · 读取器、临时路径与环境

A 独立复核 [Windows](../../tools/os0/objects-windows.json)、[WSL](../../tools/os0/objects-linux.json)。从工作树根运行 `python -B tools/os0/objects.py`，WSL 用 python3。沿用 [141](../../tools/os0/FILES.md) 非提升身份和本地文件系统检查。每端两轮各用私有临时目录，比对后输出。

- L44。两次独立打开 abcdef。第一个读 ab，改名后在原路径新建 new。第二个仍读 a，位置分别 2、1。第一个短读 cdef 后遇 EOF，追加 g 后能继续读 g。截到长度 1，位置保持 7。相对定位 -8 失败，errno 22，位置仍为 7。在偏移 7 写入 h，第一个读 h，第二个读六个零和 h。Windows 显式允许共享读、写和删除。仅测系统同步文件对象，X 的结果交付、撤销与授权另验。
- L13。用真实非文本名创建、枚举、改名、读回、删除。记录原始单元，Windows 用 UTF-16LE 字节，WSL 为无效 UTF-8 字节。子进程分别接收清空、显式空值和相同非文本值，逐项核对存在性、空串和与参数相等。嵌零路径被 Python 拒绝，未创建截断前缀。沿用 [135](../../tools/os0/LEXICAL.md) 仅词法分解合成 UNC，未访问共享。
- 跨卷分别在 Windows 工作树和本地临时卷、WSL ext4 和共享内存临时卷的自建目录间尝试改名。均报告 errno 18，Windows 另有 winerror 17。源数据不变且目标不存在。同卷单机无此环境时记 unavailable，不能据此判定通过。未测断电、网络卷或挂载切换。
