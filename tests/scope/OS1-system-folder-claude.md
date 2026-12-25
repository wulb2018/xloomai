# OS1 · 带结构化错误的文件夹依赖

由测试员 A 验收。依据 [fs.md 第 2.1 节](../../spec/fs.md)、[std.md 第 18 节](../../spec/std.md)、[读取示例](../../spec/examples/folder_errors.x) 和 [159 的文件库范围](OS1-file-errors-codex.md)。SF1–4 可先独立验证。SF5–7 用已支持新接口的宿主在 Windows 和 Linux 实测，仅用自建临时目录。

| 编号 | 范围 | 预期 |
| --- | --- | --- |
| SF1 | 双接口声明、可选依赖、`give` 匹配 | `fs.Folder@1`、`system.Folder@1` 互不替代。`list` 和 `about` 使用原 `fs.Entry`，`place` 和 `can_write` 仍原样返回。其余成员的错误按完整接口区分 |
| SF2 | `x check`、`x lower`、`x build --json` | 同一线用两个键时各自保留接口名和可选标志，构建清单都写 `folder`。`program` 和普通用户接口不变。两个版本成员顺序与效应一致 |
| SF3 | 错误传播和效应 | 可将 `system.SystemErr` 直接返回或用 `?`。不能当作 `fs.FsErr`。缺少 fire 或补偿按原规则报错。负 start、len 在宿主仍断线 |
| SF4 | 未放行、显式放行、权限边界 | `x run` 未放行提示正确的键，已给 `--allow-read` 或 `--allow-write` 时不重复提示。只导入模块不申请权限。旧接口的提示和 JSON 不变 |
| SF5 | 只读、受保护、非法、缺失、系统拒绝、正常与短读 | 同一失败的来源、类别、域和码按平台核对，错误不出现路径或系统消息。成功短读和 EOF 仍为成功。含高位的 NTSTATUS 不变成负数 |
| SF6 | 混用、重新放行、取消和换线 | 同线不同键、同键新旧线双向切换、旧调用迟到及再放行，分别核对编解码、权限、撤权与排空。旧接口布局和错误文本不变 |
| SF7 | 写操作和结果不确定 | 追加一次只追加一份。只读拒绝确认完成零字节，无法确认部分写入时不得填零。目录操作不以条目数冒充字节。不操作真实回收站 |
| SF8 | 离线读写与旧错误 | 先织入 `testing.FakeFolder as storage` 再织入 `testing.FakeSystemFolder as files`。核对九种操作的结果与内容，底层错误按 `system.from_fs` 转换，操作名对应成员，来源未知，原始码未记录 |
| SF9 | 离线指定错误 | 先后指定两个 `SystemErr`，穿插 `place`、`can_write`。仅交付后者一次，含高位原始码、未知量、结果确定性和重试建议。追加失败不写，底层已准备的失败仍可交付，随后正常写入一次 |
| SF10 | 离线共享与隔离 | 两个别名使用同一 `storage` 时共享内容，各自的待交付错误互不影响。负起点或长度仍断线。缺少 `storage` 不能自动取得磁盘权限。写入仍需要 `fire` 和补偿 |

SF8–10 依据 [testing.md 第 4.1 节](../../spec/testing.md)，用 `x test` 独立验收，不要求真实目录。
