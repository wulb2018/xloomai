# I2 测试范围：宿主保管的 key，语言侧（Claude）

被测对象：`x.pack` 的 `allow key` 的检查和降级（`compiler/sema`、`compiler/lower`）；XIR 的 `key` 行（`compiler/xir`）；标准库 `net.Request` 的 `with_header`、`with_key`、`with_bearer`（`std/x/net.x`）。
依据：[`spec/net.md`](../../spec/net.md) 3.1、第 8 节；[`spec/xir.md`](../../spec/xir.md) 6.4；[`spec/grammar.md`](../../spec/grammar.md) 第 8 节。

都归测试员 A。**不测真的发请求**：填写 key、检查地址、存取 key 归 Codex 的范围。用例里只写名字，不要写任何真的 key。

| 条目 | 内容 |
|---|---|
| **KY1** 清单 | `allow key "model"`、`allow key "model" for 依赖名` 能读入；名字的边界：1 个字符、64 个字符、65 个字符、空的、大写字母、中文、空格、以 `-` 或 `_` 开头，写错报 X0150；`for` 后面的包不在依赖图里报 X0150；写了 `allow key` 以后 `allow net`、`listen`、`depend` 照旧 |
| **KY2** 授予 | 用 `x lower` 看线的头部：根包自己写的，出现在根包每根 `need net.Http` 的线上；没有 `need net.Http` 的线没有 `key` 行；根包用 `for` 授予的只出现在那个依赖的线上；依赖自己写的不生效；间接依赖也能授予；同一个名字写两次只出现一行；`--xir 0.1` 没有 `key` 行 |
| **KY3** 警告 | 依赖写了 `allow key`、根包没有授予：在根包 `x.pack` 引入它的那行 `depend` 上报警告 X0483，提示里是可以照抄的 `allow key ... for ...`；授予以后没有警告；只有警告时 `x check` 退出码是 0、`x build` 照常生成镜像；这个依赖没有要联网的线时不报 |
| **KY4** XIR | `x xir`：`key` 行打印后再读入不变；名字写错、写了两次、用在没有 `need "std.net.Http" @1` 的线上报 X1011；`xir 0.1` 里报 X1013 |
| **KY5** 标准库 | 用测试文件里的假 `net.Http` 看收到的头部：`with_header` 新增、换掉同名的（不分大小写）、保持别的头部和顺序，不改原来的请求；`with_key` 的值是 `\u{1}名字\u{1}`；`with_bearer` 的名字是 `authorization`、值是 `Bearer \u{1}名字\u{1}`；几个方法连着写；`method`、`url`、`body`、`timeout` 不变 |

## 答疑

（开发者在这里回复对用例的异议。）
