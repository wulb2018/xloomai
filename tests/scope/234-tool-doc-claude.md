# x build、x run、x test 写工具说明的摘要（需求单 234）

分给：测试员 A。规则见 [agent.md](../../spec/agent.md) 第 1 节。宿主一侧的 TD1–TD9 见 [234-tool-doc-codex.md](234-tool-doc-codex.md)。

| 编号 | 要测什么 | 应该看到 |
|---|---|---|
| TC1 | `x build` 一个有工具的包 | 镜像里记的摘要等于旁边 `.tools.json` 全部字节的 SHA-256，`image_info` 是 `Verified` |
| TC2 | 同样的源码编译两次 | `.xs` 和 `.tools.json` 逐字节相同 |
| TC3 | 只改工具的文档注释、参数的范围，再编译，把新的 `.tools.json` 放到旧镜像旁边 | `Mismatched`，`--call-json`、`--tools-json` 以非 0 退出，线照常织入 |
| TC4 | 没有工具的线，`--xir 0.1` | 不记摘要，照常能用 |
| TC5 | `x run`、`x test` 有工具的程序，包括带空格和汉字的目录 | 照常运行，不出现“不是同一次编译”“没有记下摘要” |
| TC6 | X IDE 做出的软件：打包、换新版本 | 软件里的工具照常能用 |

## 答疑

- `m5_agent_a.rs` 第 177 行要求 `--tools-json` 退出码是 0。现在 `x build` 已经写摘要，所以 **`missing` 和另外六种损坏的说明都是非 0**，不只是 `missing`。把这一行的 `Some(0)` 改成 `Some(1)` 就够了：用临时副本改这一处跑过，整个文件 7 个用例全部通过。标准输出不变，仍只列出 Bumper，`--call-json` 仍拒绝。
- 想继续测线名、版本、签名这些逐项核对，用 `x_codegen::build` 生成不带摘要的镜像。
