# L16 · 目录观察与离线 CLI

独立验证归 A。仓库根离线执行 cargo build --workspace，再运行 `python -B tools/os3/listings.py`。WSL 在 tests/runner/linux.sh 同步的 Linux 副本使用 python3。脚本只在新建的临时树放样本，构建 listings.x，使用只读 Changes 和两根独立匿名管道。CLI 用同一份 spec/examples/changes.x，不授予目录权限，标准输入为空，标准输出重定向为 JSON。

1. 取第一份快照并关闭观察，核对读取器配额回落。观察空档修改非文本名文件、移出 away、新增 extra。跨观察代 compare 实测一项修改、一项缺失、一项新增。Windows 原名 UTF-16 单元为 109、55296，WSL 原名为 6d ff，分别核对原始单元和 Base64。
2. 新观察容量为 1。用管道确认完整基线交付后才让并发写入线程移走 slot、创建同名新对象、新增六项。写入后连续两次 next 均为 overflow，离线 decide 两次都要求重扫。新的完整快照交付后零等待为 timeout。compare 报六项新增，slot 只列入 conflicts。验证本地有界队列溢出，未强制系统内核丢包。
3. 快照不完整和根身份变化分别返回 incomplete 和 root_changed，命令退出 1。成功路径退出 0，输出不含 ESC。每次调用后核对授权根和外部保留样本共 12 个文件的名字、文件编号和字节。双端均未观测到误删或改写。撤权后宿主资源快照归零。该检查只覆盖样本树及指定时点。
