# 文件操作的结构化结果

要在多次读取中保留同一个已打开文件和独立位置，见[只读文件读取器](#只读文件读取器)。原 Folder.read 每次按路径打开。

嵌入式宿主在原来调用 `Folder::perform` 的位置选择 `perform_detailed`，只调用一次。两个入口走同一个分派、授权和平台操作。原入口只取 `Report.result`，旧 `Folder@1` 的布局、分支和文本不变。

```rust,ignore
let report = folder.perform_detailed(request, &own);
let detail = report.detail;
if let Some(cause) = detail.failure {
    // 仅处理枚举、固定操作名与数量。宿主仍需决定允许公开哪些字段。
    record(detail.operation, cause.source, cause.reason, cause.raw);
}
let answer = report.result;
```

`result` 保留本地兼容值，可能含路径、文件内容或系统消息。不要将它直接用于遥测或作为新接口的诊断文本。`detail` 不保留上述内容，也不记录偏移量。操作名固定为 `fs.list`、`fs.about`、`fs.read_text`、`fs.read`、`fs.write`、`fs.append`、`fs.make_folder`、`fs.rename`、`fs.remove`。

## 来源与原始码

- `Cause` 在错误产生处记录，随后给兼容错误补路径或改分支时沿用。例子是查询文件下面的子项。兼容分支为 Missing，详细原因仍可为 WrongKind。只读授权、宿主保护、隐藏名等策略拒绝分别是 Policy 下的 ReadOnly、Protected 和 Forbidden。非法路径为 Library / InvalidPath。实际系统权限失败为 System / PermissionDenied。
- `RawCode::Value` 保留域及全部 32 位。Linux 读取 errno，Windows 的 std::io 错误及直接返回失败的 Win32 调用保存 Win32 码。NtCreateFile 等保存转换前的 NTSTATUS，未识别状态走原有 DOS 转换生成兼容错误。回收站接口返回的 HRESULT 单独记录。码是观测到的这一层的值，不逆推更底层的码。
- `Absent` 表示本层已确认没有原始码，包括本地校验及无原始码的标准库错误。`Unrecorded` 表示历史路径没有提供足够信息，例如 Windows 回收站只有综合拒绝结果时，来源记 Unknown。Reconstructed 预留给用已有数值重建的错误。兼容消息转换不构成新的系统失败。
- 新增详细信息不重试，不补做目标探测。保留原来的平台行为，包括 Windows 占用重试、Linux 打开被中断后的处理、核对链接和目录种类。只记录最终返回的错误。已有目录的 make_folder 是成功，Linux 中间的 EEXIST 不作为失败上报。列表中按原规则忽略的条目、清理失败和早期重试不另作错误历史。

## 完成量

- `unit` 对读写为 Bytes，对 list、about 为 Entries，对目录、改名和移除为 Operations。后者表示一次完整请求，不能据此推断创建了几层目录。列表计交付项。读文本按解码及去 BOM 前读入的字节计。未指定请求数量时 requested 为 None。
- 读失败仍记录本次已读入的字节。成功短读与正长度请求在 EOF 返回空都可观察到 EOF，读满或零长度请求不证明已到 EOF。`eof_observed` 为假仅表示未观测到。读取失败不靠返回空内容推断。
- 前置校验拒绝时 completed 为 Some(0)。可能已有副作用的阶段失败时，完成量缺乏证据就用 None，outcome_known 为假。包括逐级创建、临时文件替换、改名和回收站。策略或输入错误建议 No，其余默认 Unknown。没有证据时不建议 WhenReady。
- 追加遇错时，已成功写入的前缀计入 completed，按本次写调用的返回值累加。无法确认前缀时保留 None。即使已确认部分字节，整个操作仍可能有其他影响，outcome_known 为假，已写入部分时 retry 为 No。不能通过前后文件长度推算，也不能自动重放原请求。

## X 调用

[宿主](../core/src/runtime/v5/allowed/files.rs)在原阻塞任务里调用一次 `perform_detailed`。旧 `std.fs.Folder@1` 仍取兼容结果。新 `std.system.Folder@1` 共享成功值，失败只按 [detail 的映射](../core/src/runtime/v5/allowed/system.rs)交付 `SystemErr`，不提取本地消息，也不再次访问文件。

- operation 原样传递。System 对应 os，其余来源按同义分支映射。Missing、AlreadyExists、InvalidPath、WrongKind、NotText 分别对应 not_found、already_exists、bad_path、wrong_kind、invalid_utf8。只读授权、保护对象与隐藏名统一为 policy / permission_denied，系统权限拒绝为 os / permission_denied。RootChanged 对应 other("root_changed")。常见 I/O 按 ErrorKind 细分，其余 I/O 为 other("io")。
- 原始域为 errno、win32、ntstatus 或 hresult，u32 无损转 I64。Absent 与 Unrecorded 分别对应 absent 和 not_recorded。字节量转 Progress.bytes，每项未知或超过 I64 时独立给 none。非字节操作给 not_applicable。outcome_known 与 retry 按同义字段传递。
- 新接口的参数超过本地编解码容量时，尚未执行操作，返回 library / too_large、absent、完成零字节（适用时）、结果确定、不可重试。返回值超限则保留操作已有的完成量和确定性。文件库自身的读写额度仍按策略处理。负起点或长度仍断线。
- 阻塞任务异常退出且没有报告时，给 library / failed、absent、完成量未知、结果不确定、重试建议未知。未放行、撤权、取消、线故障和参数地址无效仍走各自原有通道。Folder::open 与 holds 不在 perform_detailed 的观测范围内。

## 只读文件读取器

仅供 Rust 嵌入者使用的[同步接口](src/reader.rs)。从已经放行的 Folder 按相对路径打开。和 perform_detailed 一样，own 由可信宿主传入，使用与 Folder::root 相同形式的已解析绝对路径，包含要保护的目录与文件。没有保护项时才传空切片。沿用逐段打开、名称、链接和普通文件检查。放行根本身处于受保护目录时也拒绝打开。

```rust,ignore
let mut reader = folder.open_reader("logs/today.bin", &own)?;
let first = reader.read(32)?;
let next = reader.position();
let header = reader.read_at(0, 8)?;
reader.set_position(next)?;
reader.close();
```

| 操作 | 位置和结果 |
| --- | --- |
| open_reader | 只读打开一次。每个 Reader 的初始位置为 0。打开错误的 operation 为 fs.open_reader |
| position、set_position | 查询或设置绝对字节位置。可定位到文件末尾之后，不扩展文件。超过 I64 最大值给 fs.reader.set_position 的 InvalidPosition，保持原位置 |
| read | fs.reader.read 从顺序位置读取。仅在成功后按实际返回的字节数推进 |
| read_at | fs.reader.read_at 从指定位置读取。成功、短读或失败均不改变顺序位置 |
| close、析构 | close 消耗 Reader。离开作用域自动关闭，无需再调 close。不导出句柄、克隆或按路径重开 |

- 两种读取都需要独占借用。跨线程共享由宿主串行化，想要独立位置时另外打开。Windows 的 seek_read 会移动系统文件位置，Linux 的 read_at 不移动。实现把逻辑位置单独保存在 Reader，每次底层读取都显式传入偏移，无需保存或恢复系统游标。
- 单次容量上限为 MAX_PART（4 MiB），超限给 Policy / TooLarge。起点和起点加容量都必须在 0 到 I64 最大值之间，溢出给 Library / InvalidPosition。先核对容量再核对范围，拒绝时未读任何字节。没有负值的 u64 入参，未来从有符号值转换前还需检查负数。
- 成功返回 ReadChunk，含 bytes 和 Detail。零容量不发起 I/O，不确认 EOF。单次底层读取不足时继续读取，直到读满、正容量读取返回零或出错。读满不证明 EOF。短读或正容量 EOF 都成功，eof_observed 为真。文件以后仍可增长。
- 失败返回 Detail。requested 是本次容量，completed 是已经由成功读取确认的字节数。若读到一部分后出错，丢弃本次数据，保留已知完成量，顺序位置不提交。不报告系统内部无法观察到的传输量。错误不含路径或文件内容。
- 保存的是已打开的文件对象。改名、原路径重建或成功替换后，旧读取器仍针对原对象，新打开的读取器访问当时路径对应的对象。对原对象本身的修改可能可见。系统可能拒绝替换正在使用的文件，不承诺跨平台都能替换。

读取器本身没有运行时授权代，也不因丢弃 Folder 或路径变化自行撤销。嵌入者须控制其寿命。接入 X 前的[资源登记与排空要求](../OS1-resources.md#183-只读文件读取器)仍待实现。
