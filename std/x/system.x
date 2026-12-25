// std.system 的错误转换只处理已有值。Folder 和 Program 通过放行的提供方取得系统错误。
use std.date
use std.fs
use std.io
use std.process
use std.time

/// 错误的来源。用已有数值重新构造的错误不能算作本次系统调用失败。
pub choice Origin {
    os
    policy
    library
    reconstructed
    unknown
}

/// 原始码。absent 表示确认没有，not_recorded 表示当时没有记录。
pub choice RawCode {
    present(domain: String, code: I64)
    absent
    not_recorded
}

/// 跨平台的原因。新类别通过 other 保留稳定的名称，不放入诊断文本。
pub choice ErrorKind {
    not_found
    already_exists
    bad_path
    wrong_kind
    permission_denied
    busy
    too_large
    invalid_length
    invalid_position
    invalid_capacity
    invalid_state
    invalid_utf8
    unexpected_eof(available: Option[I64])
    would_block
    closed
    broken_pipe
    timed_out
    cancelled
    failed
    other(name: String)
}

/// 字节数指本次请求和实际完成的量。none 与 some(0) 不同。
pub choice Progress {
    not_applicable
    unknown
    bytes(requested: Option[I64], completed: Option[I64])
}

/// 对原请求的建议。when_ready 要等条件变化，不能据此自动重放有副作用的操作。
pub choice Retry {
    unknown
    no
    when_ready
}

/// operation 用固定的操作名，不填路径或输入内容。outcome_known 表示是否知道操作的实际效果。
pub record SystemErr {
    operation: String
    origin: Origin
    kind: ErrorKind
    raw: RawCode
    progress: Progress
    outcome_known: Bool
    retry: Retry
}

/// 用户放行的文件夹。与 fs.Folder@1 使用相同的成功值和效应，失败直接返回结构化错误。
pub interface Folder @1 {
    /// 放行目录的完整路径。
    fn place() -> String
    /// 用户是否允许写入。
    fn can_write() -> Bool
    /// 列出一层可见项。
    fn list(path: String) -> Result[List[fs.Entry], SystemErr]
    /// 查询文件或目录。
    fn about(path: String) -> Result[fs.Entry, SystemErr]
    /// 读取 UTF-8 文本。
    fn read_text(path: String) -> Result[String, SystemErr]
    /// 从 start 起最多读取 len 个字节。两个数都必须非负。
    fn read(path: String, start: I64, len: I64) -> Result[Bytes, SystemErr]
    /// 写入整个文件。
    fn write(path: String, data: Bytes) -> Result[Unit, SystemErr] uses fire
    /// 在文件末尾追加。
    fn append(path: String, data: Bytes) -> Result[Unit, SystemErr] uses fire
    /// 创建目录，包括缺少的上级目录。
    fn make_folder(path: String) -> Result[Unit, SystemErr] uses fire
    /// 移动或改名，不覆盖已有目标。
    fn rename(path: String, to: String) -> Result[Unit, SystemErr] uses fire
    /// 放入回收站。
    fn remove(path: String) -> Result[Unit, SystemErr] uses fire
}

/// 读取器编号。提供方还要核对调用者、放行代和对象身份。
pub distinct ReaderId = I64

/// 一次读取的内容。eof 只表示本次实际观察到文件末尾。
pub record ReadChunk {
    data: Bytes
    eof: Bool
}

/// 在放行目录中打开普通文件，持续读取同一次打开的对象。
pub interface Readers @1 resource {
    /// 每次打开都有独立的逻辑位置，从零开始。
    fn open(path: String) -> Result[ReaderId, SystemErr]
    /// 交付成功后按实际交付量推进。
    fn read(id: ReaderId, len: I64) -> Result[ReadChunk, SystemErr]
    /// 按绝对位置读取，不影响顺序读取。
    fn read_at(id: ReaderId, start: I64, len: I64) -> Result[ReadChunk, SystemErr]
    /// 下一次顺序读取的字节位置。
    fn position(id: ReaderId) -> Result[I64, SystemErr]
    /// 设置顺序位置，可超过末尾。
    fn set_position(id: ReaderId, start: I64) -> Result[Unit, SystemErr]
    /// 放弃本次打开的读取器。
    fn close(id: ReaderId)
}

/// 直接观察到的进程终态。没有取得状态时不从其它数字推算。
pub choice ExitStatus {
    exited(code: I64)
    signaled(number: I32)
    unknown
}

/// 一次程序调用成功交付的结果。程序的退出码可以非零。
pub record ProcessOutput {
    status: ExitStatus
    out: Bytes
    err: Bytes
    out_cut: Bool
    err_cut: Bool
}

/// 仅观察到程序以零退出码结束时为真。
pub fn (o: ProcessOutput) is_ok() -> Bool {
    return o.status == ExitStatus.exited(0)
}

/// 至少一路输出有因容量限制而丢弃的字节。
pub fn (o: ProcessOutput) is_cut() -> Bool {
    return o.out_cut or o.err_cut
}

/// 此次失败出现在哪一步。错误的具体原因见 ProcessFailure.cause。
pub choice ProcessPhase {
    request
    directory
    launch
    running
    response
    unknown
}

/// 启动与否和进程终态分开。started(unknown) 表示已启动但没有观察到终态。
pub choice ProcessState {
    not_started
    started(status: ExitStatus)
    unknown
}

/// 调用失败。内置提供方的 cause.operation 为 "process.run"。
pub record ProcessFailure {
    cause: SystemErr
    phase: ProcessPhase
    state: ProcessState
}

/// 用户放行的程序。沿用 process.Call、工作目录检查、时限和取消规则。
pub interface Program @1 {
    /// 程序的完整路径。
    fn place() -> String
    /// 运行一次，分别返回程序结果或调用失败的证据。
    fn run(call: process.Call) -> Result[ProcessOutput, ProcessFailure] uses fire
}

// 旧的文件和程序接口没有承诺出错前完成了多少，也没有区分策略与系统拒绝。
fn legacy(operation: String, kind: ErrorKind, progress: Progress) -> SystemErr {
    return SystemErr {
        operation: operation,
        origin: Origin.unknown,
        kind: kind,
        raw: RawCode.not_recorded,
        progress: progress,
        outcome_known: false,
        retry: Retry.unknown,
    }
}

/// 转换 Folder@1 的错误，丢弃路径和原因文本。operation 由调用者提供，例如 "fs.read"。
pub fn from_fs(operation: String, error: fs.FsErr) -> SystemErr {
    const kind = match error {
        bad_path(_) => ErrorKind.bad_path
        missing(_) => ErrorKind.not_found
        exists(_) => ErrorKind.already_exists
        wrong_kind(_) => ErrorKind.wrong_kind
        not_text(_) => ErrorKind.invalid_utf8
        too_large(_) => ErrorKind.too_large
        denied(_) => ErrorKind.permission_denied
        busy(_) => ErrorKind.busy
        failed(_) => ErrorKind.failed
    }
    return legacy(operation: operation, kind: kind, progress: Progress.unknown)
}

/// 转换 Program@1.run 的错误。超时不提供退出码或信号。
pub fn from_process(error: process.ProcessErr) -> SystemErr {
    const kind = match error {
        denied(_) => ErrorKind.permission_denied
        timeout => ErrorKind.timed_out
        failed(_) => ErrorKind.failed
    }
    return legacy(operation: "process.run", kind: kind, progress: Progress.not_applicable)
}

fn memory(operation: String, kind: ErrorKind, progress: Progress) -> SystemErr {
    const retry = match kind {
        would_block => Retry.when_ready
        _ => Retry.no
    }
    return SystemErr {
        operation: operation,
        origin: Origin.library,
        kind: kind,
        raw: RawCode.absent,
        progress: progress,
        outcome_known: true,
        retry: retry,
    }
}

// 内存精确读失败没有消耗数据。现有的可读量和本次读取量不同。
fn short_input(operation: String, needed: I64, available: I64) -> SystemErr {
    return memory(
        operation: operation,
        kind: ErrorKind.unexpected_eof(available: some(available)),
        progress: Progress.bytes(requested: some(needed), completed: some(0)),
    )
}

/// 转换 std.io 内存游标的读取或定位错误，保留精确读取所需的字节数。
pub fn from_cursor(operation: String, error: io.IoErr) -> SystemErr {
    const kind = match error {
        invalid_length => ErrorKind.invalid_length
        invalid_position => ErrorKind.invalid_position
        unexpected_eof(needed, available) => {
            return short_input(operation: operation, needed: needed, available: available)
        }
    }
    return memory(operation: operation, kind: kind, progress: Progress.not_applicable)
}

/// 转换 std.io 有界缓冲的错误。失败时没有读走或写入字节。
pub fn from_buffer(operation: String, error: io.BufferErr) -> SystemErr {
    const kind = match error {
        invalid_capacity => ErrorKind.invalid_capacity
        invalid_state => ErrorKind.invalid_state
        invalid_length => ErrorKind.invalid_length
        would_block => ErrorKind.would_block
        too_large => ErrorKind.too_large
        closed => ErrorKind.closed
        invalid_utf8 => ErrorKind.invalid_utf8
        unexpected_eof(needed, available) => {
            return short_input(operation: operation, needed: needed, available: available)
        }
    }
    const progress = match kind {
        invalid_capacity => Progress.not_applicable
        _ => Progress.bytes(requested: none, completed: some(0))
    }
    return memory(operation: operation, kind: kind, progress: progress)
}

/// 同一提供方内的消息通道编号。
pub distinct ChannelId = I64

/// 等待任务组编号。
pub distinct GroupId = I64

/// 单次选择等待编号。
pub distinct WaitId = I64

/// 已消耗的消息，或最先观察到的结束原因。
pub choice WaitEnd {
    message(channel: ChannelId, data: Bytes)
    drained(channel: ChannelId)
    expired
    cancelled
    failed(cause: SystemErr)
}

/// 有界字节消息与单次选择等待。时间为提供方本地单调毫秒。
pub interface Events @1 {
    fn now_ms() -> I64
    fn channel(capacity: I64) -> Result[ChannelId, SystemErr]
    fn send(id: ChannelId, data: Bytes) -> Result[Unit, SystemErr]
    fn close(id: ChannelId) -> Result[Unit, SystemErr]
    fn release(id: ChannelId) -> Result[Unit, SystemErr]
    fn group() -> Result[GroupId, SystemErr]
    fn select(owner: GroupId, sources: List[ChannelId], deadline: I64) -> Result[WaitId, SystemErr]
    fn take(id: WaitId) -> Result[Option[WaitEnd], SystemErr]
    fn cancel(id: WaitId) -> Result[Bool, SystemErr]
    fn stop(owner: GroupId) -> Result[I64, SystemErr]
    fn finish(owner: GroupId) -> Result[Unit, SystemErr]
}

/// 请求与完成量都已知且相容时返回差值。零不代表操作整体成功。
pub fn (p: Progress) remaining_bytes() -> Option[I64] {
    match p {
        bytes(requested, completed) => {
            const total = requested else {
                return none
            }
            const done = completed else {
                return none
            }
            if done < 0 or total < done {
                return none
            }
            return some(total - done)
        }
        _ => {
            return none
        }
    }
}

/// 只有确认未产生效果、完成量为零的非空字节操作才提示等待条件改变。
pub fn (e: SystemErr) wait_for_ready() -> Bool {
    if not e.outcome_known or e.retry != Retry.when_ready {
        return false
    }
    if e.kind != ErrorKind.would_block and e.kind != ErrorKind.busy {
        return false
    }
    return match e.progress {
        bytes(requested, completed) => completed == some(0) and requested.unwrap_or(0) > 0
        _ => false
    }
}

/// 同时核实状态和原因，避免把超时、未知终态或矛盾记录当成未启动。
pub fn (failure: ProcessFailure) confirmed_not_started() -> Bool {
    if failure.state != ProcessState.not_started or not failure.cause.outcome_known {
        return false
    }
    if failure.cause.operation != "process.run" or failure.cause.progress != Progress.not_applicable {
        return false
    }
    return match failure.phase {
        request => true
        directory => true
        launch => true
        _ => false
    }
}

/// 标准流由宿主逐项放行。程序不能传入描述符。
pub choice Standard {
    input
    output
    diagnostic
}

/// 终端尺寸为字符格数。未知时不假设默认尺寸。
pub record TerminalSize {
    columns: I64
    rows: I64
}

/// redirected 与无法查询分开，后者由 info 返回错误。
pub choice Endpoint {
    redirected
    terminal(size: Option[TerminalSize], color: Bool)
}

/// hidden 和 raw 仅限本次终端读取，结束时由提供方恢复原状态。
pub choice InputMode {
    normal
    hidden
    raw
}

/// 一次有界操作。每次读取量与写入总量上限均为 4 MiB。
pub interface Console @1 {
    fn info(stream: Standard) -> Result[Endpoint, SystemErr]
    fn read(len: I64, mode: InputMode) -> Result[ReadChunk, SystemErr] uses fire
    fn write(stream: Standard, parts: List[Bytes]) -> Result[I64, SystemErr] uses fire
    fn flush(stream: Standard) -> Result[Unit, SystemErr] uses fire
}

/// 单调计时。调用者只在同一提供方、同一代内使用得到的读数。
pub interface Clock @1 {
    fn zone(name: String, year: I64) -> Result[date.ZoneTable, SystemErr]
    fn tick() -> Duration
    fn sleep_until(deadline: time.Deadline) -> Result[Duration, SystemErr]
}
