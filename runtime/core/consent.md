# 本机目录审批与重新放行

[DirectoryBook](src/consent.rs) 只支持可信代理向已审核应用临时放行只读 std.os.Directory@1。对应 [Permissions](../../ide/recovery/permissions.x) 的本地历史。应用、页面、模型都不能自行填写身份或访问账本。

## 双方的记录

- 宿主为每个主体和本地目录提供方分配独占私有文件。首次用 create，以后只用 recover。Windows 使用受保护的目录和独占句柄，Linux 要求文件无组或其他用户权限且只有一个硬链接。最多 128 次批准，撤销不抹除历史。不得自动删档重建。文件摘要用于发现损坏，不能防止整份旧文件回滚。原件丢失、写入失败或无法确认最新代时停用并核实。
- 可信代理核实 Request 的应用、发布者或内容身份、主体、用途、目标线和键、绝对目录、策略版本及当前撤销代。不接受敏感操作、转授和预览。目录范围绑定原始路径、卷与对象编号、创建时间。系统不能提供这些证据时不沿用。文件系统标识可能被再利用，来源不可靠、挂载变化或无法确认连续性时必须更换授权代并重新展示。
- 本地历史和提供方分别持久化，任何一方的肯定都不能代替另一方。每次保存必须等到成功。失败、响应丢失或两侧记录不同步时保持禁用并人工核对。两份文件之间没有跨进程事务。

## 可信代理的调用顺序

1. 用 offer 产生一次申请。把 value 交给 X 的 present，展示完整 Presentation 和 Offer.path() 对应的原始目录。目录摘要不能代替用户可见路径。只有用户明确同意记住后才使用原 Presentation 调用 decide。等待保存成功，重新核实 Request，调用 approve 并核对两端编号。
2. 重开时从提供方 proof 重新取得证据，调用 X 的 may_request 并保存时间下界。只有明确允许才进入 with_directory。不要在等待调用时复用旧的身份和策略证据。
3. 独占指定 Runtime 的线和键，不允许并发换线、替换放行或其它调用。with_directory 核对后将同一已打开的目录对象交给运行时。闭包里驱动激活并限时执行一次操作，结束时收回并等待排空。参数 wait 限制放行和排空等待，操作本身须另设截止时间。到期限制重新放行。只有实际使用和清理均成功才用原 proof 调 X 的 used 并保存。
4. 撤销时先关闭代理入口。仍有在途调用时由管理线程用 revoke_local 收回并确认排空。序列化调用账本 withdraw，随后调用 X 的 withdraw 并保存。任何一侧失败都不能继续自动沿用。

Windows 和 Ubuntu WSL 的临时目录验证使用独立 X 调用方枚举目录，创建子目录返回 permission_denied。更换发布者、同名目录替换、授权代变化、敏感操作、转授和预览均被拒绝。提供方撤销并重开账本后，即便尚未同步的 X 历史仍返回允许，提供方也不再放行。未验证真实用户审批界面、跨机器或断电回滚。

## 程序和命令

使用 [consent::Book](src/consent/scoped.rs)。每个主体每类 Provider 独立私有目录、独立账本、独立 Permissions 实例和 keep。旧 DirectoryBook 文件保持兼容，不能跨类打开。沿用上面的保存、失败停用、撤销和防回滚要求。

1. 首建 Book::create(path, principal, Provider::Program)，重开 Book::recover。命令单独用 Provider::Command。Subject 由可信代理核实，version 是调用方版本或不可变内容身份，verified 必须为真。敏感、转授、预览、未知和过期都不沿用。
2. 按 [Launch](src/consent/scoped/launch.rs) 填写绝对 executable、绝对 directory、完整 args（不含程序名）、timeout_ms（1 到 3600000）、background=false。只有独立策略核准该原生程序、参数、加载依赖及执行上下文为低风险前台操作才能置 reviewed_foreground=true。禁止把任意 shell、脚本解释器、可变插件、敏感参数或后台任务当成已审核命令。按类型构造 Action::Program(&launch) 或 Action::Command(&launch)。只支持直接启动，空环境、空输入，输出和错误各限 16 MiB。
3. book.offer(&subject, &action, expires) 的 value 交 present。可信界面另展示完整请求、程序路径、工作目录、参数边界、内容摘要和限制，账本只留参数摘要。decide 保存后用 book.approve(offer, &subject, &action) 核对编号。重新取 book.proof(n, &subject, &action)，经 may_request 保存允许后才 book.run(n, &subject, &launch)。只在成功后记 used。返回 Completion 的 code 是原执行器兼容退出码，非零须单独处理。
4. 不把审批转为通用 Program 授权。普通执行器按名再次启动，不能单独保证身份。此入口每次重查程序卷、编号、创建时间、路径、完整内容和工作目录对象。Windows 只在可信本地盘使用，持有无写入和删除共享的 exe 与逐级禁止删除的目录句柄，不支持可重定向盘符、可写映射或不可信加载目录。Linux 仅普通非提权 ELF，检查源执行权，从同一批核验字节建立封存 memfd，保留原 argv[0]。要求支持 /proc、执行快照和创建时间。依赖自身镜像路径、系统签名或路径强制策略的程序不得使用快照。两端都不提供恶意程序沙箱。
5. 一次一调用。撤销可由另一线程 book.withdraw(n) 停止并持久化，再 book.drain(n, wait) 确认退出。返回 false 继续等待，出错停用。同步 X 撤销并保存。超时或撤销不能回滚已经发生的外部效果。

## 单工具与文件

同样使用 Book。每类用单独状态目录和 Permissions。所有类型都能用 book.binding(&subject, &action) 查询 X 的 latest，账本已满时也可查。只取完全相同范围最后一次批准，最新一次过期或撤销后不得退回旧编号。preview 只用于展示，确认时重新检查并用 present 生成可消费的 Presentation。其余步骤同上。

- Provider::Connector 使用可信 [Connector](src/consent/scoped/connector.rs)。inspect 按当前会话及本次参数核实身份、凭据代、无密钥目标、传输、工具名、完整声明字节及敏感性，构造 Action::Tool(&tool)。实际调用 book.call_tool(n, &subject, &session, name, &arguments) 再次 inspect。批准适用于该单个工具的低风险请求，不跨工具。dispatch 必须持有同一认证会话，原子核对 expected，按本次参数走宿主出站审批和期限，轮询取消并在清理完成后返回。不能固定会话、核实来源或确定敏感性时拒绝，严禁让网页实现该接口。没有自动联网、凭据读取或 MCP 目录改动。Offer.path 为空，展示可信元数据，凭据只用代号。
- [Leaf](src/consent/scoped/leaf.rs) 指明目录、直属单文件名、上限 1 到 4194304 字节。Provider 和 Action 同名。ReadFile 调 book.read_file(n, &subject, &leaf)，WriteFile 和 CreateFile 各自调 book.write_file(n, &subject, &leaf, bytes)。前者只完整改写同一已有对象，后者只独占新建指定名字，已有即拒绝。两者均不返回文件内容。不能列名、删除、穿越子树或换成同名对象。现有文件按对象允许内容变化，多硬链接拒绝。可信代理必须控制父路径、并发改名与硬链接创建，不能保证时禁用。
- 写入成功表示文件已同步，未保证父目录断电持久化。撤权或失败可能留下空文件或部分改写，先人工核查，禁止重放。创建后原名已存在，不能再用新建条件核实，使用操作前保存的 proof 记 used。跨进程失联不把重新打开账本当作前一进程已排空的证明。

## 目录审批的边界

旧 DirectoryBook 的持久格式和绑定不变。with_directory 每次只能在已审核的线和键上发起一次根目录 entries，非空相对路径、第二次枚举、独立 metadata、link_target、permissions 和变更操作均拒绝。entries 的既有 ABI 仍向受信调用方返回直属项及随附元数据，桌面的 names 只向页面返回名称。普通 Runtime::allow_directory 不受此限制。

## 已有文件写前备份

可信桌面代理覆盖已有文件时，在上述 WriteFile 的 proof 和 may_request 成功后调用 `book.write_file_backed_up(n, &subject, &leaf, bytes) -> io::Result<PathBuf>`。仍使用同一审批号、主体和 Leaf，不需要读取、枚举或改名授权。审批界面应告知用户旧内容将保存在同目录 X-Recovery。返回值只包含相对路径，禁止把恢复目录授给调用方。CreateFile 继续用 write_file 独占创建。原 write_file 行为不变，备份失败不得回退到该方法。

- 只接受单链接普通文件，新旧字节都受 max_bytes 限制。对已核验对象申请非阻塞排他锁直至写入完成。父路径和 X-Recovery 必须受可信代理控制，不能与不可信用户共享。Windows 使用继承的访问控制，Linux 新建目录 0700、文件 0600。Linux 文件锁是协作锁，其他写者必须遵守。两端均不能靠文件锁阻止映射修改、改名或重新挂载。无法确保独占时停用。
- 在原目录句柄下逐段打开 X-Recovery，拒绝符号链接或重解析点。独占新建 Unix 毫秒和 128 位随机数命名的 .part，写完并同步文件后用禁止覆盖的改名发布为 .bak。Linux 额外同步两级目录。Windows 普通目录句柄不能保证目录项断电持久化。重新核验旧内容、审批有效性和文件身份后才原位改写并同步。只备份正文，不复制权限、时间等元数据。
- 备份失败不写原件。若发布后报错，错误文本含备份相对路径。若进程中断或丢失响应，用户在原文件旁的 X-Recovery 按时间查找 .bak，核实后手动恢复。.part 可能不完整，不得当作已发布备份。撤销不能撤回已写的字节，原件可能部分更改。禁止自动清理历史、重试或自动还原。只有成功才记 used。

## 项目目录内读写

[Tree](src/consent/scoped/leaf/tree.rs) 将可信项目身份、绝对根路径、根对象及每个文件上限与 Subject 绑定。ReadTree 和 WriteTree 分别使用独立私有账本、独立 Permissions 和 keep。不得沿用单文件或目录枚举的编号。按 204 展示并审批整棵目录的相应权限，桌面每次重新判断目标文件、敏感性和模型策略。示例中的 r 和 w 必须分别通过各自的 proof 和 may_request。

```rust
let tree = Tree { directory: root, project: verified_project_id, max_bytes: 65536 };
let read = Action::ReadTree(&tree);
let write = Action::WriteTree(&tree);
let bytes = readers.read_tree(r, &subject, &tree, "src/one.txt")?;
writers.create_tree_file(w, &subject, &tree, "src/two.txt", &bytes)?;
let backup = writers.write_tree_backed_up(w, &subject, &tree, "src/one.txt", b"updated")?;
```

- 传入未规范化的 UTF-8 相对名，以正斜杠分隔，最多 4096 字节、256 段。禁止空段、隐藏项、设备名、反斜杠、波浪号、尾点或尾空格、X-Recovery 以及链接。只在已存在的子目录中操作单链接普通文件，不授予列目录、改名、删除、执行或创建目录权限。写审批同时允许独占新建与先备份再覆盖，调用方必须明确选择，不自动切换。上限 1 至 65536 字节，对新旧内容分别检查。
- 逐层相对已持有的目录句柄定位。目录内换成另一个合法普通文件仍在此范围内。若要锁定具体对象，请用单文件审批。根祖先由可信代理控制，拒绝不可靠文件系统、可切换的挂载、卷别名、并发移动目录或可由其他人创建链接的环境。句柄不能保证目录在操作期间始终挂在原位置，Linux 排他锁仍需其他写者配合。
- 备份路径相对于审批根，位于目标文件旁的 X-Recovery。沿用 205 的失败恢复要求。操作中断可能已创建文件或写入部分内容，不能自动重放。先 withdraw 再 drain，排空不意味着回滚。只有成功才登记 used。
