# 测试员 A 的发现

每条一节：用例文件、期望、实际、复现命令。修好后由测试员本人标记为“已修复”。

## F-A-001　`0x_` / `0b_` 前缀后紧跟下划线未报 X0004

- 用例：cases/m1/a03-int/008-hex-leading-underscore.x、cases/m1/a03-int/011-bin-leading-underscore.x
- 范围条目：A3
- 依据：`spec/grammar.md` 第 2.5 节：`INT = 十进制 | "0x" 十六进制位 { 十六进制位 | "_" } | "0b" ("0"|"1") { "0" | "1" | "_" }`，`0x` 和 `0b` 后第一个字符必须是数字，不能是下划线 `_`
- 期望：第 5 行报 `X0004`
- 实际：没有任何诊断，直接通过
- 复现：`cargo run -p x -- check tests/tester_a/cases/m1/a03-int/008-hex-leading-underscore.x`
- 状态：已修复

## F-A-002　二进制整数出现非 0/1 数字（`0b102`）报了 X0005 而非 X0004

- 用例：cases/m1/a03-int/012-bin-invalid-digit.x
- 范围条目：A3
- 依据：`spec/diagnostics.md`：`X0004` 为数字格式错误，`X0005` 为数字后面跟了不认识的后缀；`2` 是数字而非后缀字母
- 期望：第 5 行报 `X0004`
- 实际：第 5 行报 `X0005 数字后面不能跟 '2'`
- 复现：`cargo run -p x -- check tests/tester_a/cases/m1/a03-int/012-bin-invalid-digit.x`
- 状态：已修复

## F-A-003　科学计数法指数缺少数字（`1e`、`1.5e+`）报了 X0005 而非 X0004

- 用例：cases/m1/a04-float/004-exp-no-digits.x、cases/m1/a04-float/005-exp-sign-no-digits.x
- 范围条目：A4
- 依据：`spec/grammar.md` 第 2.5 节：`指数 = ( "e" | "E" ) [ "+" | "-" ] 十进制`，尤其是 `1.5e+` 明显是缺少指数数字的格式错误，应报 `X0004`
- 期望：第 5 行报 `X0004`
- 实际：第 5 行报 `X0005 数字后面不能跟 'e'`
- 复现：`cargo run -p x -- check tests/tester_a/cases/m1/a04-float/005-exp-sign-no-digits.x`
- 状态：已修复

## F-A-004　字符字面量中的非法转义额外多报了一条 X0002

- 用例：cases/m1/a07-char/005-unknown-escape.x、cases/m1/a07-char/006-interp-in-char.x
- 范围条目：A7
- 依据：单引号内写 `'\q'` 或 `'\{'` 时，转义非法已报 `X0003`，不应再联动多报一条 `X0002`（“字符字面量没有结束，或者不是恰好一个字符”）
- 期望：只报 `X0003`
- 实际：同时报了 `5:15: X0002` 和 `5:16: X0003`
- 复现：`cargo run -p x -- check tests/tester_a/cases/m1/a07-char/005-unknown-escape.x`
- 状态：已修复
