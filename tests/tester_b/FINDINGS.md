# 测试员 B 的发现

每条一节：用例文件、期望、实际、复现命令。修好后由测试员本人标记为“已修复”。

## F-B-001　类型路径的最后一段不是 UpperCamel 时没有报错

- 用例：cases/m1/b02-name/014-type-ref-snake.x
- 范围条目：B2
- 期望：报 X0101。文法 5.10 规定类型路径的最后一段必须是 UpperCamel；2.3 节写明命名风格是文法的一部分，类型类名字不对报 X0101
- 实际：`fn f(x: not_a_type)` 没有任何诊断
- 复现：cargo run -p x -- check tests/tester_b/cases/m1/b02-name/014-type-ref-snake.x
- 状态：已修复

## F-B-002　只检查包里的一个源文件时也报了 x.pack

- 用例：tests/names_cli.rs 的 `one_file_also_reports_other_files_syntax_errors_and_the_manifest`
- 范围条目：E14
- 期望：`x check` 一个源文件时，报这个文件的错误，以及包里其他文件的语法错误；`x.pack` 的错误只在检查目录时出现（modules.md 第 6 节，范围 E14）
- 实际：检查 `with-pack-error/a.x` 时，除了 `a.x` 和 `b.x` 的 X0102，还报了 `x.pack:5` 的 X0150
- 复现：cargo run -p x -- check tests/tester_b/cases/m2/e14-cli/with-pack-error/a.x
- 状态：已按答疑更正。modules.md 第 6 节改为：检查单个文件时，`x.pack` 的错误也要报告。测试已改为要求 X0150
