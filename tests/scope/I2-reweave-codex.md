# I2 测试范围：换掉自己 `reweave`，运行时侧（Codex）

被测对象：`runtime/abi`、`runtime/execution`、`runtime/core`、`runtime/agent`、`runtime/host`。
依据：[types.md](../../spec/types.md) 8.6，[xir.md](../../spec/xir.md) 6.3、7.6，[std.md](../../spec/std.md) 第 8 节。用法见 [runtime/README.md](../../runtime/README.md) 的“I2 换掉自己”。

分工：**全部归测试员 B（Grok）**。语言侧的检查和降级在 [I2-reweave-claude.md](I2-reweave-claude.md)，归测试员 A。

要点：

- 从 [upgrade.x](../../spec/examples/upgrade.x) 改出几个版本：正常的，织入体里 `fail` 的，先 `wait` 再 `fail` 的，`keep` 换了类型的。每个版本编到放行目录下各自的子目录里。
- 换线在调用结束以后进行。用 `Runtime` 直接测时，登记后要调用 `settle` 或 `run_until`，再用 `Runtime::current(原编号)` 取现在的编号。
- 判断结果用事件 `Rewoven`，不要只看工具返回的 `ok`。

| 条目 | 内容 |
|---|---|
| **RS1** 换成功 | `keep` 的值保留，`var` 重新求初始值，再调用时执行的是新版本。主版本不同也能换。登记以后删掉或改写镜像文件，仍换成登记时的内容。连续换多次，用最早的编号仍能查到现在的线。xhost 的编号始终不变，正常结束时退出码为 0 |
| **RS2** 新版本织入失败 | 织入体 `fail`、下标越界、`wait` 以后再 `fail`、缺少必需的依赖、`migrate` 失败，都退回旧版本，`keep` 保留。旧版本的织入体和工具都能读到原因。随后换成正常版本成功，`last_failure` 变成 `none`。退回以后 xhost 的退出码仍为 0 |
| **RS3** 登记被拒绝 | 没有放行、绝对路径、`..`、反斜杠、空路径、经目录联接或符号链接离开放行目录，都是 `denied`。文件不存在、路径是目录，是 `missing`。不是镜像、镜像截断、线的全名不同，是 `bad_image`。`keep` 结构不合且没有 `migrate`、接口和现有的使用者不合，是 `conflict`。同一次调用登记两次，第二次是 `busy`，第一次仍然有效。被拒绝以后旧版本照常工作 |
| **RS4** 请求作废 | 登记以后工具断线、`trial` 条件不成立、`pay` 超出预算，都不换线。作废以后可以再次登记，上次失败的原因不变 |
| **RS5** 结果和旧镜像 | 工具返回字符串常量，拿着 `ToolOutput` 推进换线。线已换成新版本，结果仍能读出旧版本的内容，旧编号没有 Removed。放掉结果再推进，才有 Removed，`unmapped` 为 `Some(true)` |
| **RS6** 顺序 | 登记前后各写一次 `fire ... after quiet`，两次都在旧版本撤下以前触发，顺序不变。这时本线另有调用停在 `wait`，换线不等它，它收到取消。HTTP 请求先由旧版本做完，换线期间到达的请求由新版本回答，连接不断 |
| **RS7** 并发 | 几个线程不断调用加一的工具，同时反复换成正常版本和换坏的版本。最后的计数等于成功返回的次数。宿主用 `Runtime::reweave` 换线时也一样。拆完以后 `live_region_bytes` 为 0，没有 `unmapped` 为 `Some(false)` 的事件（用默认的加载器） |
| **RS8** 其他宿主 | `x test` 里返回 `denied`，`last_failure` 是 `none`。`Runtime::for_test` 调用 `allow_reweave` 报错。放行目录不存在、织入以后才放行，都报错。工具说明的 `effects` 含 `reweave` 时可以列出和调用 |
| **RS9** 手写 XIR | 织入体、`undo` 和 `after quiet` 的动作里调用 `host.reweave`，运行时报告故障，不换线。只有返回 3 和 4 时写入原因 |

## 答疑

（开发者在这里回复对用例的异议。）
