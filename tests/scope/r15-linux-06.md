# Linux 安装包验证与测试计数

| 编号 | 要测什么 | 应该看到什么 |
|---|---|---|
| A1 | 分别用 bash -n 检查 prepare.sh、pack.sh、verify.sh，复核工作流差异 | 无语法错误，手册验证在上传前，上传范围仅含中间包 |
| A2 | 模拟已知失败、粘连的 ok 或 FAILED、正常或粘连标题后崩溃、两个同名失败目标 | 依次通过、提示少认的通过行、失败、失败、报告目标数不符、通过 |
| A3 | Windows 比对旧循环与 prepare.sh 的目录，分别带和不带 IntelliJ 插件 | 两次 diff -r 都无差异，两端都含完整 docs/errors |
| A4 | same 比对正确包，再改程序或许可、删 xtest、去执行权限、换提交、加重复文件或链接 | 正确包通过，其余退出 2 并指出问题 |
| A5 | Windows 不设 X_LINUX_BIN，PATH 中没有 wsl.exe | 退出 1，要求指定本批次的 linux-bin.tar |
| A6 | 查看 Linux package 运行及 Manual 注解 | 工作流通过，显示 Linux: passed 和真实版本 |
| A7 | 查看 Linux 的 unexpected 和 Lines not recognized | 本次修改未引入新失败，遗漏的通过行按程序计数，断言失败显示文件和行号，相同正文只列一次 |
