# R14 标准流和时钟

见 spec/std.md 第 21 节及 runtime/core/streams.md。入口 Runtime::allow_console、allow_clock、revoke_local，快照 consoles、clocks。

- 独立放行、方向、不同实例、换代和虚拟时钟。重定向二进制、分段上限、短写进度、EOF 和空操作，阻塞读写撤权并检查真实排空。禁止继承日志或工具控制通道。
- 隔离控制台或伪终端下核对尺寸、hidden、raw、互斥、成功与取消时恢复，模式设置失败不降级。不要读取实际用户输入。
- 时钟已到期、负截止、正常延时、撤权、迟到结果，版本化规则表名称、排序、覆盖边界和未授权规则。不得依赖本机时区或把名称当路径。
