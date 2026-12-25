# X45　IDE 离线恢复

这是独立的 X 包，供后面的主控和 R45 对照。运行 `x check ide/recovery` 和 `x lower ide/recovery --out target/recovery`。不需要账号、设备、网络或真实子进程，不在 IDE 发行包里装入假授权。此包不写磁盘，也不签发能力。

## 现有入口核查

- [agent.x](../x/agent.x) 的 restore_version 和 undo 从 versions 或 previous 取 ProjectFiles，写入上一版备份和当前源码。play 通过 [player.x](../x/player.x) 组装启动参数，试用和正式状态目录分开。现有操作无法证明运行中的实例已原子切换、数据可逆或故障后能恢复。
- 现有 /放手 只在当前会话放行一部分操作。程序、外部文件和交付仍需确认。配置、偏好或对话里的同意文字均不充当长期授权。
- [desktop/src/io.rs](../desktop/src/io.rs) 的 Processes 按本进程内的编号持有最多十个 Job。command_output 查询当前句柄表，重启后没有可借此接管的持久身份。定时启动也是独立请求。

## 状态交接

1. [versions.x](versions.x) 的 Versions 只保存不可变清单引用。manifest 必须唯一绑定来源、构建结果、依赖、许可与数据格式。以隔离副本试启动，用户核对变更范围后将验证结果和基准代交给 promote。新版本和回退都要求明确批准、健康、兼容，回退只指向上一版。只在副本上操作，提交时按 generation 比较交换，失败丢弃副本。格式不兼容时即使用户确认了备份也只返回 restore_separately，保留两份状态等待独立恢复。
2. Consent 记录上次审批的完整范围和序号。请求时由可信提供方取得当前调用人、发布者、对象身份、操作、限制和有效代，重新核验并检查时间。may_reopen 只允许发起重新取资源的请求。改名后对象变更、范围扩大、过期、撤销、转授、敏感操作和 Preview 都不能跳过确认。保留原始审批记录与独立撤销事件，不能用旧副本恢复权限。
3. [jobs.x](jobs.x) 的 Job 只有明确授权的常驻任务可以要求重连。监督端须再次核实 TaskKey 的五个字段和授权，不接受 PID 作为依据。accept 仅接收已验证、游标连续的字节，输出和新游标一起提交，缺口从旧游标补读。终态入库后按操作号交付，智能体持久去重后 acknowledge。进程已终止只能补读保留结果。身份不明或状态未知时交给用户核实，不能原地复活。
4. [journal.x](journal.x) 用 FakeProvider 分离外部记录和主控记录。每个操作独立保存完整内容及唯一操作号。step 返回 persist 时先持久化副本再走下一步。只有本次首次提交 dispatched 成功的执行者才可调用 perform。重启看到 dispatched 一律先查询，查不到结果即 confirm，不从进程是否存在推断写入失败。committed 后的 consult 要求接收端按操作号去重，deliver 首次成功后再推进 sent 和 acknowledged。重复调用不能增加 writes 或重复接收。此演练以两份各自原子保存的记录为前提，真实崩溃边界由 R45 验证。

所有记录可由普通 X 代码构造，只适合在可信边界内解释。用户输入、模型输出和旧日志不能自行决定 verified、approved 或 resident。实际持久存储、令牌、监督进程和桌面 UI 接入分别随 R45、X28 和 X29 验收。
