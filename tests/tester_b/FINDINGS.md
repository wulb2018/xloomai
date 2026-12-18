# 测试员 B 的发现

每条一节：用例文件、期望、实际、复现命令。修好后由测试员本人标记为“已修复”。

## F-B-001　类型路径的最后一段不是 UpperCamel 时没有报错

- 用例：cases/m1/b02-name/014-type-ref-snake.x
- 范围条目：B2
- 期望：报 X0101。文法 5.10 规定类型路径的最后一段必须是 UpperCamel；2.3 节写明命名风格是文法的一部分，类型类名字不对报 X0101
- 实际：`fn f(x: not_a_type)` 没有任何诊断
- 复现：cargo run -p x -- check tests/tester_b/cases/m1/b02-name/014-type-ref-snake.x
- 状态：待修
