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
- 状态：已修复。xir.md 3.4 现规定模块全名按 `_` + 码点十六进制 + `_` 转写；`013-tool-type`、`9digit`、`hyphen-type` 三份用例均已通过

## F-B-004　带连字符的单文件模块，库单元名没有按 3.4 转写

- 用例：tests/tester_b/tests/lower_struct.rs 的 `function_names_encode_hyphen_and_print_roundtrips`、`lower_out_writes_one_file_per_unit`
- 范围条目：L8
- 期望：xir.md 3.4、12.1 规定单元名里的模块全名也要转写。单文件 `002-int.x` 的库单元应是 `unit "002_2d_int" library`，`x lower --out` 应写出 `002_2d_int.xir`
- 实际：函数名已写成 `@002_2d_int.f`，线单元名也已转写（例如 `012_2d_strand_2d_type.Box`），但库单元仍是 `unit "002-int" library`，输出文件是 `002-int.xir`。用例运行器仍判通过，因为校验器目前接受未转写的单元名
- 复现：cargo run -p x -- lower tests/tester_b/cases/m3/l01-fn/002-int.x
- 状态：已修复。复查时库单元已是 `unit "002_2d_int" library`，`--out` 写出 `002_2d_int.xir`

## F-B-005　转写后同名的两个单文件模块一起 build 时互相覆盖

- 用例：tests/tester_b/tests/e1_build_b.rs 的 `e1_b5_digit_hyphen_unicode_and_collision`
- 范围条目：E1 B5
- 期望：`a-b.x` 与 `a_2d_b.x` 按 xir.md 3.4 都会转写成 `a_2d_b`。两个单文件模块放在同一目录里一起 `x lower --out` 或 `x build` 时，应报错，不能让后写的单元覆盖先写的
- 实际：Windows 和 Linux 上都一样。`x lower --out` 退出码 0，目录里只留下 `a_2d_b.Box.xir` 和 `a_2d_b.Reader.xir`。`x build` 也退出码 0，并打印生成了 4 个镜像，但输出目录里同样只有 `a_2d_b.Box.xs` 和 `a_2d_b.Reader.xs`
- 复现：把上述两个文件放到同一临时目录后执行 `x build a-b.x a_2d_b.x --out <目录>`
- 状态：已修复

## F-B-006　换线时旧镜像的 Removed 没有确认解除映射

- 用例：tests/tester_b/tests/e1_host_b.rs 的 `e1_host_b3_replace_keeps_slot_and_reseeds`
- 范围条目：E1 宿主 B5；runtime/README.md 写明每个 Removed 的 `unmapped: Some(true)` 表示已确认解除映射
- 期望：`--replace` 换掉 Counter 时，旧镜像的 Removed 也应带 `unmapped: Some(true)`
- 实际：换线过程中出现 `Removed { id: 2, name: "counting.Counter", unmapped: None }`。进程结束时剩下的 Bumper、DoubleCounter 的 Removed 是 `Some(true)`。xhost 只把 `Some(false)` 当成失败，所以这次命令仍退出 0
- 复现：`x build runtime/host/demo/counting.x --out <目录>` 后执行 `xhost Bumper.xs Counter.xs --replace 2 DoubleCounter.xs --call 2.get`
- 状态：已修复
