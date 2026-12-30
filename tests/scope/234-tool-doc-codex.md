# 工具说明和镜像配对的测试范围

本表由测试员 A 负责，编号 TD1–TD9。行为见 [M5 模型工具](../../runtime/README.md#m5-模型工具)，表项格式见 `x_abi::v6::TOOL_DOC`。

带摘要的镜像用 `x_codegen::build_with_tools(unit, path, Some(doc))` 生成，或者运行 `xir-build 输入.xir 输出.xs 单元名.tools.json`，输入用 `x lower --out` 得到。`x_codegen::build` 生成不带摘要的镜像，可以当作旧镜像。只在临时目录里改说明文件。

| 编号 | 范围 | 预期 |
|---|---|---|
| TD1 | 同一个单元编译两次。传说明、不传说明、没有工具的线传了说明、XIR 0.1 的单元传了说明 | 每种都逐字节相同。摘要等于说明文件全部字节的 SHA-256，小写，只出现一次。后三种不记摘要，和 `build` 的结果相同 |
| TD2 | 五种状态：`NoTools`、`Verified`、`Mismatched`、`Missing`、`Unrecorded` | `image_info` 的 `tool_pairing` 对得上。`Verified`、`Unrecorded` 能 `Tools::bind`。`Mismatched` 的原因含“不是同一次编译的，请重新运行 x build”，`Missing` 的原因含文件路径。没有工具的线和以前一样 |
| TD3 | 说明只差一个字、LF 换成 CRLF、少末尾换行、只改 `effects`、开头多一个 BOM、换成不是 UTF-8 的内容 | 都是 `Mismatched`，`tool_document` 是空的 |
| TD4 | `Missing` 的几种来由：没有文件、同名的是目录、没有读的权限、没有摘要并且不是 UTF-8 | 都不影响织入 |
| TD5 | `Mismatched`、`Missing` 时用原生 `--call`，由别的线通过接口调用 | 照常成功 |
| TD6 | 换线：事务换线、`Runtime::update`、`--control` 的 `replace`、线换掉自己、换线失败后退回。新版本分别是 `Verified`、`Mismatched` | 换线都成功。不相同时新版本的工具不能用，不沿用旧说明。退回以后旧版本的状态和说明不变。织入后改磁盘上的文件不影响已经织入的线 |
| TD7 | 装插件（`insert`），说明相同和不相同 | 都装得上。不相同时只有这根插件的模型工具不能用。要用户同意时，提示里写出不能用的原因 |
| TD8 | `xhost --call-json`、`--tools-json`、`--control` 的 `call` 和 `tools` | 前两个遇到 `Mismatched`、`Missing` 写出原因并以非 0 退出，`--tools-json` 先照样列出其余的线。`call` 的 `error` 里有原因，`tools` 跳过这根线。`Unrecorded` 在标准错误提示，同一个镜像一次运行只提示一次，`--control` 暂不提示 |
| TD9 | 改镜像里的表项：摘要写成大写、长度不对、含别的字符、key 不是 `sha256`、保留字段不是零、有两项、没有工具却有这一项。真正的旧 v5、v6 镜像 | 前几种拒绝织入，并说明是工具说明的摘要有问题。旧镜像仍能织入和调用 |

这只保证同一次编译，不是防篡改，不用测重算摘要的情况。

## 答疑

- **`m5_agent_a.rs` 的 `m5_ma1_ma2_tools_json_validation_v5_v6_and_reweave` 要改。** 它的 `missing` 一项要求缺说明时 `--tools-json` 退出码是 0。现在要给出原因并以非 0 退出，标准输出不变，仍只列出 Bumper。
- 同一个用例里另外六种损坏的说明，现在 `x build` 还没有写摘要，所以仍是退出码 0。`x build` 改用 `build_with_tools` 以后，它们都会先被判为“不是同一次编译的”，退出码也变成非 0。想继续测线名、版本、签名这些核对，请用 `x_codegen::build` 生成不带摘要的镜像。
