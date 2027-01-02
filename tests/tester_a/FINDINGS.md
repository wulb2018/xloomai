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

## F-A-005　嵌套 `during` 块使用外层 `during` 块的局部变量时报 `X1101`

- 用例：cases/m3/l10-state-machine/003-nested-during-captures-outer-local.x
- 范围条目：L10
- 期望：源码已通过 `x check`（语法、名字、类型全部合法），降级应正常通过并生成合法 XIR（不属于 `spec/xir.md` 12.5 列出的不支持写法）
- 实际：第 22 行报 `X1101 降级暂不支持：名字 'v'（标准库还没有实现）`
- 复现：`cargo run -p x -- cases tests/tester_a/cases/m3/l10-state-machine/003-nested-during-captures-outer-local.x`
- 状态：已修复

## F-A-006　单文件用例文件名（数字开头/含 `-`）降级自定义类型时生成非法 XIR 类型名（`X1001`）

- 用例：cases/m3/l09-strand-header/001-state-deps-tools-and-types.x、cases/m3/l12-act-undo-fire/002-do-undo-fire-and-quiet.x、cases/m3/l13-together-pay-trial/001-together-record-and-for.x、cases/m3/l13-together-pay-trial/002-pay-and-trial-in-fn-and-weave.x
- 范围条目：L9、L12、L13
- 期望：按 `tests/README.md` 命名规范编写的单文件用例（如 `001-foo.x`）在降级自定义 `record`/`choice` 时，生成的 XIR 单元应能通过 `x xir` 校验和打印往返
- 实际：函数名已将 `-` 转写为 `_2d_`，但类型表和接口/工具签名里的自定义类型全名仍原样输出 `001-state-deps-tools-and-types.Inner`，导致 `x xir` 报错 `X1001 类型 '001-state-deps-tools-and-types.Inner' 写错了：'001' 不是类型名`
- 复现：`cargo run -p x -- cases tests/tester_a/cases/m3/l09-strand-header/001-state-deps-tools-and-types.x`
- 状态：已修复

## F-A-007　圆括号内嵌套大括号时（如 `xs.map(|x| together { ... })`），词法器仍吞掉了大括号内的换行

- 用例：cases/w1/v6-lambda-waits/003-lambda-together-x0442.x
- 范围条目：W1 V6（兼及文法 3 节规则 3）
- 依据：`spec/grammar.md` 第 3 节规则 3 规定“大括号 `{ }` 之内的换行**不会**被忽略”。在 `xs.map(|x| together { ... }.a)` 中，lambda 只能作为列表方法的参数写在 `(...)` 内，因此 `together { ... }`（或 `match x { ... }`）必然嵌套在 `(...)` 之内
- 期望：正常通过语法分析，并在类型检查阶段报 `X0442`（lambda 里不能写 `together`）
- 实际：词法器仅用 `depth` 计数 `(` / `[` 而未区分最内层括号是否是 `{`，导致 `together {` 后面的换行被吞掉，语法阶段即报 `6:9: X0020 期望换行，遇到名字 'a'`，无法到达 `X0442`
- 复现：`cargo run -p x -- check tests/tester_a/cases/w1/v6-lambda-waits/003-lambda-together-x0442.x`
- 状态：已修复

## F-A-008　`x tools` 生成 Schema 时丢失了泛型类型参数上的限制（如 `List[String len 1..=2]`）

- 用例：`tests/tester_a/tests/m5_tools_a.rs`（`m5_f_a_008_list_element_refinement_in_schema`）
- 范围条目：M5 A5 / MA3
- 依据：`spec/agent.md` 第 3 节规定“宿主按 `input_schema` 校验模型给的参数（包括记录、列表里面的限制）”。当工具参数写成 `items: List[String len 1..=2] len 1..=2` 时，`x check` 通过，列表外层的 `minItems`/`maxItems` 正常生成，但元素类型 `String len 1..=2` 的限制被丢弃
- 期望：`items` 的 Schema 中 `"items"` 为 `{"type": "string", "minLength": 1, "maxLength": 2}`
- 实际：`x tools` 输出 `"items": {"type": "string"}`，不含 `minLength`/`maxLength`，导致宿主按 Schema 校验时放行超长列表元素
- 复现：`cargo test -p tester_a --test m5_tools_a m5_f_a_008_list_element_refinement_in_schema`
- 状态：已修复

## F-A-009　`x lower` 将浮点一元负号（如 `return -1.0`、`-1.0 / 0.0`）错误降级为 `fconst.f64 0.0`

- 用例：`tests/tester_a/tests/m5_tools_a.rs`（`m5_f_a_009_unary_neg_float_lowering`）
- 范围条目：M5 MA4（在测试非有限浮点数 `-Infinity` 时发现）
- 依据：`return -1.0` 和 `return -1.0 / 0.0` 是合法的 `F64` 表达式
- 期望：`return -1.0` 降级出 `-1.0`（或 `fneg`），`return -1.0 / 0.0` 运行时返回 `"-Infinity"`
- 实际：`x lower` 把 `return -1.0` 直接降级成 `v0 = fconst.f64 0.0; return v0`，把 `return -1.0 / 0.0` 也降级成 `fconst.f64 0.0; return v12`，导致运行时返回 `0.0` 而非 `-1.0` / `"-Infinity"`
- 复现：`cargo test -p tester_a --test m5_tools_a m5_f_a_009_unary_neg_float_lowering`
- 状态：已修复

## F-A-010　Linux 上等待 SSE 事件流期间调用 `Server::stop()` 误报“服务还没有给出结果就断开了”，未报告停止

- 基线提交：`fc3815b`
- 用例：`tests/tester_a/tests/os2_abi_and_mcp_162_a.rs`（`i2_162_mcp_deadlines_concurrency_stop_and_errors`，Windows 通过，Linux 失败）
- 范围条目：`I2-162-linux.md` MD5
- 依据：`tests/scope/I2-162-linux.md` MD5 要求“等待期间 stop 能及时解除调用并报告停止”
- 期望：在等待 `text/event-stream` 响应期间调用 `Server::stop()` 后，调用及时返回并报告已停止（如“已经停掉了”，与 Windows 及停后调用一致）
- 实际：Linux 上 `tcp.shutdown(Shutdown::Both)` 使阻塞中的读返回 EOF（`Ok(0)`），`follow()` 返回 `Ok(None)`，`ask()` 未先检查 `self.sockets.is_closed()`，直接返回 `MCP 服务“mock162”出错：服务还没有给出结果就断开了`
- 复现：`wsl.exe bash tests/runner/linux.sh`（或 Linux 上 `cargo test -p tester_a --test os2_abi_and_mcp_162_a i2_162_mcp_deadlines_concurrency_stop_and_errors`）
- 状态：已修复（`2b69c933` 修复，Linux 复验通过）

## F-A-011　`var` 绑定的 `Bytes` 执行 `set b[0] = 9` 在检查期未报 `X0712`，降级阶段才报 `X1101`

- 基线提交：`ffbd9c1`
- 用例：`tests/tester_a/tests/r14_language_a.rs`（`r14_f_a_011_ls6_set_bytes_index_x0712`）
- 范围条目：`R14-language-claude.md` LS6
- 依据：`spec/types.md` 附录 A 规定 `Bytes` 不可变；`spec/diagnostics.md` 规定 `X0712` 覆盖“`set` 的目标不能修改（...、`Bytes` 的一个字节等）”；`R14-language-claude.md` LS6 要求 `set b[0] = 1` 在编译时报错
- 期望：`var b = Bytes.of([1, 2]); set b[0] = 9` 在 `x check` 阶段报 `X0712`
- 实际：`x check` 返回退出码 0、没有任何诊断（`compiler/sema/src/check.rs` 中检查 `self.typed.types.get(&key(base))` 未命中 `Ty::Bytes`）；继续执行 `x lower` 才在第 3 行报 `X1101: 降级暂不支持：这种位置的赋值`
- 复现：`cargo test -p tester_a --test r14_language_a r14_f_a_011_ls6_set_bytes_index_x0712`
- 状态：已修复（`lang-14` / `7a288b7` 修复，复验通过）

## F-A-012　（范围/规范疑问）`match` 记录模式中未知字段报 `X0170`、重复字段报 `X0172`，与 `R14-language-claude.md` LM5 写明的 `X0311`/`X0314` 不一致

- 基线提交：`ffbd9c1`
- 用例：`tests/tester_a/tests/r14_language_a.rs`（`r14_lm1_to_lm5_match_patterns_exhaustiveness_and_guards`，当前兼容两种错误码）
- 范围条目：`R14-language-claude.md` LM5
- 依据：`R14-language-claude.md` LM5 写“记录里写了没有的字段、重复的字段 → `X0313、X0311、X0314`”；而 `spec/diagnostics.md` 定义 `X0170` 为名字没有定义、`X0172` 为同一处名字重复定义、`X0311` 为模式与类型不符、`X0314` 为空范围或缺字段未写 `..`
- 期望：明确记录模式中未知字段、重复字段应以 `X0170`/`X0172` 为准（更新范围/规范说明）还是改为 `X0311`/`X0314`
- 实际：`P { nope: 1, .. }` 报 `X0170`（`记录 P 没有叫 nope 的字段`）；`P { x: 1, x: 2 }` 报 `X0172`（`field x appears twice in this pattern`）
- 状态：规范疑问（待确认）

## F-A-013　（规范疑问/实现不一致）`a << 1 >> 1` 报 `X0301`，与 `spec/grammar.md` 6.5“移位类 `<< >>`”的分组描述不一致

- 基线提交：`ffbd9c1`
- 用例：`tests/tester_a/tests/r14_language_a.rs`（`r14_f_a_013_lb3_shift_class_chain`）
- 范围条目：`R14-language-claude.md` LB3
- 依据：`spec/grammar.md` 第 6.5 节层级 3 写明“加法类 `+ -`、乘法类 `* / %`，位运算 `&`、`|`、`^`、移位类 `<< >>`”且“同一串里只能用其中一类……位运算每一种各是一类”，按字面 `<<` 与 `>>` 同属“移位类”
- 期望：若按 `grammar.md` 6.5，`a << 1 >> 1` 属于同一类（移位类）不应报 `X0301`；若有意把 `<<` 与 `>>` 拆成两类，建议在 `grammar.md` 6.5 明确写成“移位 `<<`、`>>` 每种各是一类”
- 实际：`compiler/syntax/src/expr.rs` 未把 `BinOp::Shr` 归入 `BinOp::Shl`，`a << 1 >> 1` 报 `X0301: >> cannot follow << without parentheses`
- 复现：`cargo test -p tester_a --test r14_language_a r14_f_a_013_lb3_shift_class_chain`
- 状态：已修复（`lang-14` / `7a288b7` 修复，复验通过）
