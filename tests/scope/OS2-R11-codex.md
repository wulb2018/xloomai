# R11 验收范围

入口见 runtime/core/native/sqlite/README.md 和 spec/abi-examples/sqlite/README.md。由测试员独立选择用例。

1. 真实 X 只绑定系统库，禁止回落 Model。对照 186 的系统符号、8 个事务状态和五行，区分空 BLOB、NULL、未绑定、中文和内含零字节。验证 reset 保留绑定、clear 清除和列复制。
2. 核对错误发生处的阶段、码、事务状态。重复键 19/2067，finalize 仍消耗语句，忙关闭 5 后保留连接，旧代及错误父项拒绝。
3. 通用 private 接口拒绝标准库、远程、效应与 ABI 不匹配。同一授权串行，不得跨实例接管。检查活动语句和事务未结束时撤权、换线、拆出与阻塞中断，实际释放后才算排空。
