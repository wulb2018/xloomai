# X05　自定义提供方的资源协议

由 A 检查 [语义](../../spec/types.md) 和 [Counters 示例](../../spec/examples/resource_provider.x)。只验证本地资源签名、显式绑定与现有 ABI 的兼容性。

1. RP1　示例 parse、fmt、check、lower、build，另测跨模块导入、同名普通接口、普通变量名 resource。remote 与 resource 不能同时写。
2. RP2　缺 open 或 close、open 不返回 Result 或成功值为 I64、close 多参数或带效应、act、借用参数错名或另一种编号，均 X0716。
3. RP3　额外参数、普通成员返回值、open 错误中出现编号，含多层 Option、List、泛型记录、选择、区分类型，报 X0716。合法递归类型不得死循环。
4. RP4　去掉接口标记仍以 resource 打开报 X0713。复制、换键、闭包或并行捕获报 X0714。跨等待借用成功，分支关闭后复用报 X0715。
5. RP5　用自建 X 提供方实际织入并调用。普通 const、Live、Socket 和 Readers 原有行为不变。运行时验证权限、撤权与释放另验。
