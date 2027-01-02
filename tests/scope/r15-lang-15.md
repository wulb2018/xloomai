# 模块常量和诊断说明

A1 到 A4 分别在普通函数、线的工具、含 wait 的循环验证。

| 编号 | 试法与期望 |
|---|---|
| A1 | limits 内 step 为 3、total 为 step * 2，调用处 step 为 10，limits.total 仍是 6。 |
| A2 | 同名参数、for、lambda、match 和 if const 绑定各试一次，仍是 6。 |
| A3 | 两层转引各加本模块的 step（1 和 2），结果 9。 |
| A4 | 取完常量再读调用处的 step，仍是 10。 |
| A5 | 不同名的程序对比前后镜像，逐字节相同。 |
| A6 | x help 中 check 说明连续，explain X0314 同时演示空范围与漏字段的错误和修正。 |
