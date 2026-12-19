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

## F-B-003　单文件模块名里的数字开头或连字符写进类型全名后，XIR 校验失败

- 用例：cases/m3/l03-data/013-tool-type.x、cases/m3/l03-data/9digit.x、cases/m3/l03-data/hyphen-type.x
- 范围条目：L3、L8
- 期望：降级生成的线单元通过 XIR 校验，并且打印后再读入不变。xir.md 3.4 规定自己定义的类型写成模块全名加类型名；单文件模块的全名是文件名去掉 `.x`。范围文件写明单文件用例的模块名就是文件名，例如 `003-bad`
- 实际：工具返回 `Point` 时，类型表和工具签名写出了模块全名，但校验按标识符读类型名。`013-tool-type.Point` 报 ``013` 不是类型名`；`9digit.Point` 报 ``9digit.Point` 不是类型名`；`hyphen-type.Point` 报在第 7 个字符处多出了内容。三份打印后再读入都失败。包模块名是 `snake_case` 时（`014-pack-type`）可以通过
- 复现：cargo run -p x -- cases tests/tester_b/cases/m3/l03-data/013-tool-type.x
- 状态：待修
