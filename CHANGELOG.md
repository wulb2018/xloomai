# 更新日志

## 还没有发布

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
