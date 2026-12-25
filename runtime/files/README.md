# 文件操作的结构化结果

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

## 完成量与后续接入

- `unit` 对读写为 Bytes，对 list、about 为 Entries，对目录、改名和移除为 Operations。后者表示一次完整请求，不能据此推断创建了几层目录。列表计交付项。读文本按解码及去 BOM 前读入的字节计。未指定请求数量时 requested 为 None。
- 读失败仍记录本次已读入的字节。成功短读与正长度请求在 EOF 返回空都可观察到 EOF，读满或零长度请求不证明已到 EOF。`eof_observed` 为假仅表示未观测到。读取失败不靠返回空内容推断。
- 前置校验拒绝时 completed 为 Some(0)。可能已有副作用的阶段失败时，完成量缺乏证据就用 None，outcome_known 为假。包括逐级创建、临时文件替换、write_all 部分写入、改名和回收站。不会补猜已写数量。策略或输入错误建议 No，其余默认 Unknown。没有证据时不建议 WhenReady。
- 未来版本可在 `runtime/core/src/runtime/v5/allowed/files.rs` 的阻塞任务中选择详细入口。与纯 X `std.system.SystemErr` 对接时，operation 原样传递，System 对应 os，其余来源按同义分支映射。Missing、AlreadyExists、InvalidPath、WrongKind、PermissionDenied 等对应 not_found、already_exists、bad_path、wrong_kind、permission_denied。细分类别可用 other 的固定名称，不能传调试字符串。码域用 errno、win32、ntstatus、hresult，u32 无损转 I64。Absent 与 Unrecorded 分别对应 absent 和 not_recorded。字节量转 Progress.bytes，超过 I64 的量不能截断。非字节量在 X 端未扩展前用 not_applicable。outcome_known 与 retry 按同义字段传递。旧 FsErr 的转换只能保留旧值已有的信息。

本次没有改变 X 的接入方式。Folder::open、holds、运行时进入文件库前的拒绝和取消不属于 perform_detailed 的观测范围。
