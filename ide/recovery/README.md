# X45 与 X29　IDE 恢复

这是独立的 X 包，供后面的主控和 R45 对照。运行 `x check ide/recovery` 和 `x lower ide/recovery --out target/recovery`。不需要账号、设备、网络或真实子进程，不在 IDE 发行包里装入假授权。原来的状态机不写磁盘，也不签发能力。新增 Inbox 在实际调用时需要单独授权的只读回执和任务监督者。

## 现有入口核查

- [agent.x](../x/agent.x) 的 restore_version 和 undo 从 versions 或 previous 取 ProjectFiles，写入上一版备份和当前源码。play 通过 [player.x](../x/player.x) 组装启动参数，试用和正式状态目录分开。另有[显式运行中换版](../x/README.md#运行中退回上一版)，依靠运行时批量换线，成功后再写回源码。与 Versions 的离线演练分开，尚未整合不可变清单、独立试启动、跨进程提交恢复或并行实例。
- 现有 /放手 只在当前会话放行一部分操作。程序、外部文件和交付仍需确认。配置、偏好或对话里的同意文字均不充当长期授权。
- [desktop/src/io.rs](../desktop/src/io.rs) 的 Processes 按本进程内的编号持有最多十个 Job。command_output 查询当前句柄表，重启后没有可借此接管的持久身份。定时启动也是独立请求。

## 状态交接

1. [versions.x](versions.x) 的 Versions 只保存不可变清单引用。manifest 必须唯一绑定来源、构建结果、依赖、许可与数据格式。以隔离副本试启动，用户核对变更范围后将验证结果和基准代交给 promote。新版本和回退都要求明确批准、健康、兼容，回退只指向上一版。只在副本上操作，提交时按 generation 比较交换，失败丢弃副本。格式不兼容时即使用户确认了备份也只返回 restore_separately，保留两份状态等待独立恢复。
2. Consent 记录上次审批的完整范围和序号。请求时由可信提供方取得当前调用人、发布者、对象身份、操作、限制和有效代，重新核验并检查时间。may_reopen 只允许发起重新取资源的请求。改名后对象变更、范围扩大、过期、撤销、转授、敏感操作和 Preview 都不能跳过确认。保留原始审批记录与独立撤销事件，不能用旧副本恢复权限。
3. [jobs.x](jobs.x) 的 Job 只有明确授权的常驻任务可以要求重连。监督端须再次核实 TaskKey 的五个字段和授权，不接受 PID 作为依据。accept 仅接收已验证、游标连续的字节，输出和新游标一起提交，缺口从旧游标补读。终态入库后按操作号交付，智能体持久去重后 acknowledge。进程已终止只能补读保留结果。身份不明或状态未知时交给用户核实，不能原地复活。
4. [journal.x](journal.x) 用 FakeProvider 分离外部记录和主控记录。每个操作独立保存完整内容及唯一操作号。step 返回 persist 时先持久化副本再走下一步。只有本次首次提交 dispatched 成功的执行者才可调用 perform。重启看到 dispatched 一律先查询，查不到结果即 confirm，不从进程是否存在推断写入失败。committed 后的 consult 要求接收端按操作号去重，deliver 首次成功后再推进 sent 和 acknowledged。重复调用不能增加 writes 或重复接收。此演练以两份各自原子保存的记录为前提，真实崩溃边界由 R45 验证。

所有记录可由普通 X 代码构造，只适合在可信边界内解释。用户输入、模型输出和旧日志不能自行决定 verified、approved 或 resident。实际持久存储、令牌、监督进程和桌面 UI 接入分别随 R45、X28 和 X29 验收。

## Inbox · 接续受管任务

[接收组件](inbox.x) 只供可信 IDE 主控使用，不能注册给用户模型、项目或插件。编译 `x build ide/recovery --offline --out target/recovery`。将 recovery.Inbox 的 supervisor 键绑定到[原监督对象或同一日志恢复的对象](../../runtime/core/jobs.md)，receipts 仅可读取当前已认证主体的业务回执目录。目录须由可信接收端独占写入，与任务输出路径、项目和模型可写范围隔离。允许写入的 Folder 会被拒绝。此处未将组件装入默认桌面启动器。

1. 首次登记由独立发起端完成，授权后台常驻后才可交给此组件。接收端在同一次持久提交中保存已接收的业务结果和 checkpoint.json，UTF-8，最多 65536 字节。内容使用公开的 Checkpoint，第 1 版 progress 是 std.jobs.Progress。初始序号 0、阶段 reserved、acknowledged 为 false，lease 必须原样保存，不能用 PID 或业务名称重建。
2. poll 重新读取登记、核对监督者与上次进度，只返回紧邻的一条 incoming。按完整登记和事件序号去重，把输出通道、字节及状态与新序号一起提交。未提交时重复轮询可再次得到相同事件。waiting 表示暂无更新，review 要人工核实。拒绝损坏、超前和不一致的回执，不发起任何进程。
3. 收到 completed 并持久保存后，poll 返回 confirm。此时才能调用 confirm，它再次核对登记和终态，成功后返回 true。若回答丢失，先 poll，监督者已接收时为 done。更换业务回执要串行，不能把确认结果套给另一个任务。已确认任务的旧序号副本必须核实，不能当新任务启动。
4. 实测使用临时 Rust 嵌入端、独立测试发起线、只读目录与一份真实监督日志。两端同一代先持久化终态，销毁并恢复运行时再确认，重新恢复后查 done。该验证没有模拟整机断电，也没有证明日常 IDE 主控已按上述要求原子保存用户数据。实际启动器仍需完成绑定及接收端事务。

## 小任务的本地事务

Archive 是独立的第 2 版接收端，直接把输出和进度放在同一份 archive.json，适合短任务。Inbox 仍用原来的 checkpoint.json，供已有外部事务的接收端使用。同一任务只能指定一个接收端。两个组件均未接到默认启动器。

1. 可信主控可以按下一节登记任务，或为已经登记的任务在独占目录创建 UTF-8 的 JobArchive。version 为 2，events 为空列表，progress 是真实登记、序号零、阶段 reserved、acknowledged 为 false。宿主将同一目录分别以只读 Folder 和可写 Files 绑定给 receipts、files，另绑定原来的 supervisor。禁止对模型、预览或其他写入方开放。首次核对后同一实例只处理这一登记。
2. 调用 advance，windows 只选择文件名编码。每次先从头校验全部历史，再从监督者取得紧邻的一条。写同目录临时文件，复核旧回执，再请求持久替换。最多 128 条，编码后总计最多 1 MiB。超限保留原进度，转交可处理长日志的受信接收端。waiting 稍后再查，review 交给用户核实。
3. stored 要核对 evidence。publish_failed 也可能目标已改变。核对 visible、file_synced 和 directory_synced，必要时以 snapshot 重读比对。无法确定持久性时暂停确认，交给主控另行保存或核实。不得因目录同步失败就重写或重启。ready 仅表示文件里的终态与监督日志相符。
4. 可信主控确认业务结果已可靠保存，再用 snapshot 中的 progress 显式 confirm。确认前重新核对每一条输出和终态。done 后监督者可能已回收输出，回执内容依赖本地目录的完整性。进程内的 hold 无法隔离其他写入者，主控须在整个接收期间独占该目录，换任务时换目录和实例。

Windows 临时验证中，5 次发布的文件同步和可见性均为真，目录同步报 Win32 5。每次重读可见的新游标与事件，未覆盖或丢弃输出。测试端显式继续验证确认协议，不据此声称断电安全。真实启动器还需处理上述持久性决策。

## 由 X 登记、启动和取消

主控应先取得针对具体程序、参数和后台存活方式的明确许可，在同一受保护目录写入 UTF-8 的 intent.json。此目录不可作为子程序可写目录。调用者和程序身份由 [JobPolicy](../../runtime/core/jobs.md) 绑定。工具仅供已认证主控调用，不能列入模型或预览工具。禁止在参数、路径及输出中放凭据。

```json
{"version":1,"task":"build","operation":"build-17","args":["check","src"],"directory_key":null,"timeout_ms":60000}
```

- prepare(windows) 严格解析不超过 64 KiB 的计划，参数由 X 编成目标系统字符串。固定双管道、进程组、无附加环境和每路 64 KiB 上限。非空 directory_key 需要同键工作目录授权。重复调用依赖监督者对完整意图去重。返回监督日志进度，可能领先于本地 snapshot。
- 首次登记独占创建 archive.json、同步文件并回读。目录项持久性另验。文件损坏或短写不覆盖。已登记但未落下首份回执时，仅当仍为 reserved 且序号为零才允许补建。其它情况保留监督日志，交给主控核实。
- 每次启动主控先调用 prepare。只在用户已明确要求启动、计划未变且仍为 reserved 时把返回的 lease 交给 begin。返回 false 说明不应重放。启动异常时核实监督状态，不能换号重试。未决状态没有自动恢复副作用的入口。
- cancel 只接受本实例登记的 lease，可在启动前取消。运行中返回 true 表示停止请求已提交，继续 advance 直到读到终态。停止原因和退出码分开看。回执写入故障时仍可用同一实例已核对的登记请求停止。
- Windows 和 WSL 均用四个独立的宿主进程依次登记、启动、恢复确认和复查，子进程只留下一个启动标记。额外两次分别在启动前和运行时取消，前者无启动标记，后者停止原因为 requested，Windows 返回退出码 1，WSL 返回信号 9。这里只重建受控程序完成前后的宿主，未验证运行中监督服务跨系统重启。
