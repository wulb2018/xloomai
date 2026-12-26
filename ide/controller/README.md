# X29　IDE 设置主控

`x build ide/controller --offline --out target/controller-images` 生成只读的 controller.Configuration、独立授权的 controller.Editor 和 controller.Access。将 home 只读绑定到认证用户的设置目录，仅读取 settings.json。测试请用临时目录，不要传入个人配置。Configuration 没有网络、进程、凭据和写权限，单独编译时也不授予 xide.Studio 联网范围。

1. 打开设置或重载时调用 load。fresh 表示没有文件，loaded 表示格式有效，damaged 返回离线空选择并禁用旧代。过大、不可读或放行了写权限均报错。页面只收 View。读取上限 1 MiB。
2. 兼容 UTF-8 BOM 和只有 selected、profiles 的旧文件，可选 voice、pause、custom、efforts 按旧桌面规则补全。模型列表首项生效。停顿 0、3、5、8 秒有效，其余非负整数回到 5 秒。重复键、重复自定义编号、缺失已选模型、未知字段和无效类型都进入恢复状态，不写回原件。未来配置扩展需同步版本。
3. 可信主控按当前窗口实例和页面的 revision 调 route(expected, voice)。文件字节有变就作废，恢复相同内容也要重新 load。换实例时还要更换页面通道，序号不能跨实例使用。离线返回 none。route 只给可信设置桥，不能暴露给模型或应用预览。
4. 调用方仍需用 [xide.Settings](../x/model.x) 的 providers、listeners、policy 验证选择，用宿主核验自定义地址、凭据绑定与授权。这里不会通过配置签发权限。核对后文件仍可能被替换，提交时还需排他锁和再次核对。

原桌面启动器仍使用 [bridge.rs](../desktop/src/bridge.rs) 的读取和写入路径。该组件已用真实 xhost 独立验证，尚未切换默认入口。凭据仍需宿主核对目的地址并单独提交。

## 写入与备份

Editor 由可信设置窗口单独持有。home 是只读 Folder，files 是同一私有目录的可写 Files。两个授权必须同代撤换，目录和父目录不向模型、子程序、应用预览或其他非可信写方开放。不要把工具直接转发给网页。与只读实例分开管理修订号。

1. edit 返回独立草稿和本实例的 revision。已有文件先按原始字节留在本线内存中。配置损坏只给出 damaged，不把原件交给页面。
2. 由设置主控在厂商、模型、凭据及地址验证完成后，调用 save(expected, windows, settings)。仅接受完整的规范化配置。windows 由宿主指定，决定固定文件名的编码。没有提交任意路径或任意原始字节的入口。
3. 仅当用户二次确认重建损坏文件，调用 rebuild(expected, windows, number)。按正整数生成 settings-N.bak，独占创建、同步、逐字节回读。已有备份、短写、回读不符均停止，不删除备份或覆盖原件。
4. 两条路径都先锁定 settings.lock，在锁内核对原件、写同目录临时文件、再次核对、请求持久替换并回读结果。尝试写锁即消耗此次编辑资格，再次操作先 edit。锁只约束使用相同协议的写入方。写入后也需让只读 Configuration 重新 load。
5. 成功结果里的 backup 是手工备份名，evidence.backup_created 仅指发布接口自己的备份动作。如文件可见且已同步、目录同步失败而完整回读相同，返回 Saved 和原始 warning，界面应显示“设置已更新，目录同步未确认”。不能承诺断电后保留。其它发布错误保留原始证据。回读不符返回 published_unverified。遇不确定结果先核实，不能自动重写。

临时双实例验证中，Windows 遇到 Win32 5 的目录同步警告，WSL 文件和目录同步均成功。两端均拒绝过期写入、现有写锁和备份重名，成功备份含无效 UTF-8 的原件与空文件。没有读取真实用户配置。

## 聊天与语音凭据检查

Access 单独织入。由可信宿主绑定 home 到只读设置目录，approval 到另一个禁止用户和模型写入的受保护目录。credentials 绑定当前实例、用途和调用者对应的 [Vault](../../runtime/keys/VAULT.md)，不给 Administration、网络或写权限。需要凭据的聊天和语音各自使用独立实例，不接受页面提供的授权文件、目标或身份。无凭据的本机服务不调用该入口。

宿主生成 UTF-8 的 service.json，最多 64 KiB，对应 ServiceGrant。version 为 1，route 是当前授权的完整 Route，reference 是实际提供方签发的 vault.Reference。slot 对应厂商编号。purpose 分别为 chat、voice。签发前用受信厂商表或已核准的自定义地址解析并绑定精确目标，以实际主体、应用、调用者和代际为准。不要把该文件放在设置目录或作为公开部署资源。

available(voice) 核对当前模型、用途、语音停顿和自定义服务配置，借用并检查引用后关闭。重读配置和授权，首次成功在本实例固定这条授权。返回 bool 或错误，不返回身份、授权或秘密。它只反映一次检查。实际发送仍须在宿主验证目标、授权和当前代，切换账户、撤销、换代或重配后应排空并换实例。默认桌面凭据路径尚未切换。

Windows 和 WSL 各用两个临时内存库，缺文件、目的地址不符、用途交叉、配置变化、代号变更、凭据被移除时均未接受。无网络请求、真实密钥或录音。

## 换版与回退

Updates 单独织入稳定桌面宿主。绑定产品专属的 [Launcher](../../runtime/core/LAUNCHER.md)，仅向可信桌面暴露工具。不能把整个工具列表交给聊天模型或预览页。签名核验、授权差异展示、批准、健康观测和恢复许可仍由独立宿主负责。宿主须核对当前产品及 offer 返回的完整提案，包含成品摘要和权限摘要。

1. 调用 preview(operation, rollback) 只读获取完整状态和下一步。正常升级用 false，另行查看放弃或回退用 true。展示当前与目标版本、槽、配置代、阶段和动作。prompt 等待独立确认，probe 等待本次启动的健康结论，finished 停止推进，inspect 交人工检查。
2. 只把刚展示的完整 UpdateView 原样传给 proceed。它重查提案、修订、槽、配置及动作，变化时返回 refresh。没有待执行动作时不写入。每次最多提交一步，启动器在提交前再次核权。候选未启动时 discard，已切换时 restore。即使已经 committed 也可另行申请回退。
3. 每一步后重新 preview。错误、超时、取消或回执丢失时先重新读取，禁止自动重发。需要 inspect 时检查受管目录与服务状态。关闭窗口后可凭宿主保存的操作名重查，无须从客户端恢复一份可写进度。

Windows 和 WSL 用临时签名包、真实双槽目录和 X 镜像验证，两个版本采用同一份本机 x 可执行文件。模拟 Supervisor 检查切换时配置内容、提供授权和健康结论。尚未实际重启桌面或接入默认启动入口。
