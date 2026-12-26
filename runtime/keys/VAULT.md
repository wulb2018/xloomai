# 宿主身份与凭据

接口见 spec/std.md 第 27 节，调用例见 spec/examples/profile.x。只给受信的宿主配置组件管理权。普通 X 调用不接收密钥，成功借用只在当前运行时、当前实例、当前授权和当前调用作用域内有效。

## 授权与部署

- Runtime::allow_identity 中的 principal、system_roots、entropy 独立开启。Windows 使用进程令牌的 SID、组 SID 和当前系统 ROOT 视图，Linux 使用有效 UID、有效 GID 与附加组，整数用本机标识的四字节小端表示，根证书源为 /etc/ssl/certs/ca-certificates.crt。store 仅接受 system。证书标识为 DER 的 SHA-256 摘要，有效期用 Unix 秒。枚举公开信息不能代替验证证书链。getrandom 一次提供 1 到 65536 字节。
- 宿主依据当前主体、受信部署和实际调用方配置 Binding，指定非空 instance、caller、purpose、正授权代及规范化的精确 host:port。以 principal() 的 authority 和 subject 为准。不得从工具参数或前端 JSON 设置这些值。宿主负责在委托、换用户、换地址或撤权时收回、排空并重建授权。凭据接口没有网络权限。
- 每个配置槽独占存储组和受保护的日志文件。宿主以 create_new 在私有目录中创建并传给 Vault::initialize，重启只能用 Vault::open，读写方式打开且不得截断或追加。两者都要求独占文件锁。在 Linux 配置为本人所有的单链接 0600 文件，Windows 宿主保护目录 ACL。重开传入相同的初始配置和持久后端。日志包含敏感的配置元数据，禁止发布。上限为 4 MiB、512 个操作号，到达限制后需由宿主离线维护。
- 将同一个 Arc<Vault> 分别交给 Runtime::allow_credentials 与 Runtime::allow_administration，独立选择调用方、依赖键和授权时限。每个授权绑定首次使用的实例。管理授权允许在该槽已配置的后端之间迁移，提供 Rotation 后还可轮换。仅配置批准的目标，保留受信恢复来源。Credentials.check 重新读取当前代并核验绑定。关闭幂等，撤权使用已有资源表排空。
- SystemStore::new(group, Backend::Platform) 在 Windows 使用凭据管理器，在 Linux 使用会话 Secret Service。Linux 需 /usr/bin/python3、PyGObject、Secret 1 类型库、会话总线与已有默认集合。辅助进程使用私有管道，禁用用户 Python 路径，不解锁、不提示。缺少会话、集合锁定和服务缺失分别失败。Linux 的 RestrictedFile 明确选择旧受限文件，MemoryStore 只活在当前进程。External 由宿主实现 Storage。禁止自动更换存储。
- 旧配置从第 1 代开始，原名保持不变。后续名称保留 xvault- 前缀并带代号，合成名称需符合原有长度约束。禁止另一进程或旧工具同时修改专属组。跨重启验收时不能依赖内存保存旧值。Rotation::candidate 对同一操作需稳定，can_restore 必须确认发行方仍接受恢复。操作结果不确定时停止写入，核对外部状态，不自动重试。

## 恢复与验证

候选写入前记录 uncertain 并同步，核实后再发布带长度的完整快照。损坏或截断的日志拒绝重开。写入中断可以需要人工核对。切换保留原来源，撤销已切换的变更会产生更高新代。discard 只丢弃尚未启用的本次候选。原来源及已切换的历史值不自动删除。

开发实测使用临时组、临时 HOME 和隔离 GNOME 密钥环。Windows 与 WSL 的真实 profile.Profile 工具均从内存迁移到显式后端、重开日志并恢复到第 3 代。旧引用与过期版本被拒绝。合成轮换恢复到第 5 代，另验丢弃、空日志拒绝和隔离密钥环锁定。未使用真实账号凭据，未验证外部发行方、跨用户切换、掉电或恶意修改日志后的恢复。
