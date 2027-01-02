# 更新日志

## 还没有发布

语言和标准库：

- 记录和选择支持直接或互相包含，可以表示表达式树和链表。线字段的初值用到自己或后面的字段时，编译器会报 `X0332`。
- 循环里构造嵌套记录、列表和选择时减少重复复制。替换局部列表、映射或其中的一项时，能确认独占就及时归还旧的内存。
- 映射支持 `m[k]`、就地改值和 `update`。X0717 禁止会等待的可变方法持有共享列表或映射中可能失效的位置。
- 记录支持模块私有字段 `private`。记录、选择、布尔值、字节串、列表和可选值可以比较大小。无参数、无数据的选择可用 `Color.all()` 列出分支。
- 修复引用其他模块的常量时，调用处的同名局部变量会改变常量值的问题。
- `x explain` 列出诊断码，`x explain 320` 查看英文说明和修改示例，支持 `--json`。
- 记录字段可以写默认值。用 `Style { width: 2.0, ..old }` 更新一部分字段，用 `const Style { color, .. } = style` 拆开记录。
- 修复 `set b[0]` 修改 `Bytes` 时漏报 X0712 的问题。左右移位可以连续写，混用其他运算符时，X0301 指出实际相邻的两个符号。
- `for i, x in xs` 同时取序号和值，`for k, v in m` 遍历映射。范围支持 `reversed()` 和 `step`，`break` 和 `continue` 可以指定外层循环的标签。
- `if` 可以选值，如 `if member { 80 } else { 100 }`。`if const`、`while const` 可以直接取出 `Option` 里的值。
- 位运算：`&` `|` `^` `~` `<<` `>>`，整数的 `count_ones`、`leading_zeros`、`trailing_zeros`、`rotate_left`、`rotate_right`，还有 `checked_*`、`wrapping_*` 和 `wrap_to[U8](x)`。位移和 `&` 这些混着写时要加括号。
- `match` 可以写范围 `1..=9`、几个值 `1 | 2`、条件 `if`、列表 `[first, ..]`，也能直接对文字、字符和数字用。
- 列表、表、文字、`Option`、`Result` 多了三十多个方法，例如 `slice`、`chunks`、`enumerate`、`filter_map`、`sorted_with`、`entries`、`trim_start`、`map`、`and_then`、`ok_or`。`Bytes` 可以写 `b[i]`。
- 带约束的方法：`fn (s: Stack[T]) has[T: Eq](item: T)`。
- `std.text` 多了 `split_once`、`strip_prefix`、`hex`、`parse_base`、`wrap_lines`、`words` 等，还能判断字符的类别（`is_letter` 这五个）、按看得见的字切开（`graphemes`）、做 Unicode 规范化（`nfc` 这四个）；`std.math` 有整数的上下限、`is_nan`、`to_bits`。
- 新模块 `std.bigint`（多大都放得下的整数）和 `std.decimal`（没有误差的小数，算钱用）。
- 新模块 `std.args`（读命令行参数，自动写帮助）和 `std.cli`（颜色、进度条、表格，终端接口 `Terminal`）。测试用的假终端 `testing.FakeTerminal`。
- 命令行程序：`x.pack` 里写 `start 线名.工具`，用 `x run 目录 -- 参数...` 运行。示例 [pick](examples/pick/README.md) 从标准输入里挑出有某段文字的行。
- `cli.Terminal` 从缓冲里读取时不再逐行送出输出，处理大文件更快。等输入前仍会送出提示语。
- `xhost` 能直接运行自带镜像的程序文件，启动时不用解到临时目录。嵌入式宿主可用 `Runtime::weave_bytes` 织入内存中的镜像。
- `x run` 和 `xhost` 能提供更多系统接口：`cli.Terminal`、`system.Console`、`system.Clock`、`system.Events`、`os.Environment`、`os.Files`、`os.Directory`、`os.Changes`、`os.Sessions`。要新加的选项 `--allow-console`、`--allow-env`，或者原来的 `--allow-read` 这些放行。用了 `std.text` 新函数的镜像，旧的 `xhost` 运行不了。

工具：

- 宿主能在工具调用、存盘、换线和跨机器调用中读写包含自己的类型。`xhost --control` 会复用同一根线的工具说明和类型布局。
- 执行线代码的线程默认有 16 MiB 栈。`xhost`、`x run` 和 `x build --exe` 可以用 `--stack` 设置每个线程的栈大小，用 `--memory` 限制所有线合用的内存。
- Linux x86_64 安装包最低要求调整为内核 4.18、glibc 2.28，内置 OpenSSL。Windows x64 安装包最低要求为 Windows 10 1809 或 Windows Server 2019。
- 命令行程序能做成一个文件：`x build 目录 --exe 文件`。发给别人就能运行，对方不用装 X。Windows 和 Linux 都可以做，生成的文件在同一系统和处理器架构上运行。
- 栈快用完时报 `stack overflow`，不再报成非法指令。
- 报错、提示、用法说明和 `x new` 生成的文字都改成英文。编号、`--json` 的字段名和退出码不变。
- 语言服务器 `x lsp`：补全列出 `resource`、`remote`、`many`、`len`、`limit`、`quiet` 等上下文词；`reweave` 的大括号里给出 `replace`、`insert`、`retire`；膜里给出 `at`、`read`、`write`、`layered`、`shared`。
- 编辑器插件 0.1.1（VS Code、IntelliJ 系列）：高亮跟上现在的语法，见[插件说明](editors/vscode/README.md#版本)。插件单独发布，不用等下一版工具链。

## 0.1.0-beta.1

第一个公开的 beta 版：X 工具链（Windows、Linux）和 X IDE（Windows）。能做什么、不能做什么，见[发布说明](docs/release/0.1.0-beta.1.md)。

### 和之前的开发版相比

- `x test`：有测试没能运行时（例如少了 `xtest`），退出码从 0 改成 1。以前会被自动化脚本当成全部通过。
- `x test -k`：一个测试也没选中时，会在标准错误里说明。
- 编译出来的镜像记着工具说明的摘要。`.xs` 和 `.tools.json` 不是同一次编译的，宿主会说明原因并拒绝调用它的工具。**以前的 `xhost` 不能用新编译的镜像**，`x`、`xhost`、`xtest` 要一起更新。
- 版本号改成 `0.1.0-beta.1`，和开发版分开。
- 许可证定为 [Apache-2.0，附加运行库例外](LICENSE)。用 X 写的程序归写程序的人。
