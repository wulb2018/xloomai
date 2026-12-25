# OS1 · 结构化系统错误

交测试员 A。依据 [std.md 第 18 节](../../spec/std.md)和[纯 X 实现](../../std/x/system.x)。Windows 与 Linux 使用相同输入，覆盖检查、降级和镜像执行。无需真实文件、进程、网络或录音放行。

| 编号 | 范围 | 预期 |
| --- | --- | --- |
| SE1 | `from_fs` 覆盖 `FsErr` 全部分支 | 核对 `missing`、`exists`、`not_text`、`denied` 四种改名及其余同名映射。传固定操作名，路径和原因内的标记不得出现在结果或结果的 JSON 里。禁止通过原因中的数字补原始码 |
| SE2 | `from_process` 三个分支 | 操作名为 `process.run`。超时无退出码，来源未知，原始码未记录，结果不确定。普通非零退出仍是原 `Output`，无需把退出码转成错误 |
| SE3 | 内存游标实际读取、定位 | 提前遇到末尾时检查可读量、请求量、零完成量和原位置。负长度与错误位置分类不同。来源为库、原始码确无、结果确定 |
| SE4 | 有界缓冲的全部错误 | 暂时等不到数据或没有写入空间时为 `when_ready`。结束后读不满与暂时不足区别明确。失败不消耗数据，不把容量无效当成完成零字节 |
| SE5 | 用 `std.json` 往返手工构造的 `SystemErr` | 保留 `other` 的未知类别名、`reconstructed` 来源、域和码，包括 0、2147483647 及超过有符号 32 位的数。区分 `absent`、`not_recorded` 与 `present`，区分 `none`、`some(0)` 和部分完成 |
| SE6 | [报文示例](../../spec/examples/system_errors.x)跨平台 | 传 `QUJDREhpCg==` 得到标记 `41424344` 与标题 Hi。`QUI=` 在 `header.tag` 提前结束，`QUJDRP8=` 在 `header.title` 编码无效。复核输入长度上限、空标题与 CRLF |
| SE7 | 兼容性与权限 | 原接口签名、原有错误和 JSON 格式不变。只引入转换函数时无需提供方。构造 `Origin.os` 或 `Origin.policy` 不能改变宿主授权 |
