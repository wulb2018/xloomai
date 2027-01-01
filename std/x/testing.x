// std.testing：测试用的辅助函数和假的提供方（spec/testing.md 第 4 节）。只能在测试文件里使用。

use std.cli
use std.fs
use std.net
use std.process
use std.system
use std.text
use std.time

/// 任何线的句柄。测试里 `weave 线名` 得到的句柄传给这个类型的参数时自动转换。
pub distinct Handle = I64

/// 用 JSON 调用工具时的失败。
pub choice ToolErr {
    /// 参数不符合工具说明（宿主按 Schema 拒绝），或者不满足工具入口检查的限制。
    bad_args(message: String)
    /// 工具执行失败（`?`、`fail`、`cancel`），或者工具返回 `Preview`：用 `h.工具(...)` 得到草稿。
    failed(message: String)
    /// 这根线没有这个工具。
    no_tool
    /// 这根线没有激活（必需的依赖缺席）。
    inactive
}

/// 宿主对 JSON 调用的回答（xir.md 14.2 的 `host.tool_json`）。
record Reply {
    status: I64
    text: String
}

/// 像模型那样用 JSON 调用工具：先按工具说明校验参数，再经工具的入口执行。成功时返回结果的 JSON。
/// h: 线的句柄
/// name: 工具的名字
/// args: JSON 写的参数，例如 `{"by": 3}`
pub fn call_json(h: Handle, name: String, args: String) -> Result[String, ToolErr] {
    const r = call_raw(h: h, name: name, args: args)
    if r.status == 0 {
        return ok(r.text)
    }
    if r.status == 1 {
        return err(ToolErr.bad_args(message: r.text))
    }
    if r.status == 3 {
        return err(ToolErr.no_tool)
    }
    if r.status == 4 {
        return err(ToolErr.inactive)
    }
    return err(ToolErr.failed(message: r.text))
}

/// 返回 `Preview[T]` 的工具给出的草稿。在测试里调用这种工具就得到它，这时还没有执行。
/// 不提交的草稿在测试结束时作废。
pub record Draft[T] {
    /// 草稿的内容，就是给用户看的那一份。
    value: T
    /// 宿主给的编号，测试不用管。
    id: I64
}

/// 提交草稿时的失败。
pub choice ApproveErr {
    /// `apply` 里 `cancel` 了，这次提交做过的事已经撤销。
    failed(message: String)
    /// 这份草稿作废了：已经提交过，或者线已经拆出。
    gone
}

/// 像用户同意了那样提交这份草稿：执行工具的 `apply`。
/// d: 草稿
pub fn (d: Draft[T]) approve() -> Result[Unit, ApproveErr] {
    const r = approve_raw(d.id)
    if r.status == 0 {
        return ok(())
    }
    if r.status == 4 {
        return err(ApproveErr.gone)
    }
    return err(ApproveErr.failed(message: r.text))
}

/// 提前拆出一根线：照常撤销它的效应，依赖它的线停止激活。
/// h: 线的句柄
pub native fn remove(h: Handle)

/// 宿主的 `host.approve`。
native fn approve_raw(id: I64) -> Reply

/// 宿主的 `host.tool_json`。
native fn call_raw(h: Handle, name: String, args: String) -> Reply

/// 假文件夹里的一项。
record Node {
    /// 是文件夹时没有。
    data: Option[Bytes]
    modified: time.Instant
}

/// 假的文件夹：东西都在内存里，路径和出错的规则和宿主给的一样（fs.md 第 2、3 节）。用户放行了读和写。
/// 被测的线把这个依赖叫 `photos` 时，写 `weave testing.FakeFolder as photos`。
strand FakeFolder @1 {
    /// 这个文件夹。
    give folder: fs.Folder@1

    /// 路径 → 里面的东西，不包括文件夹自己。
    var nodes: Map[String, Node] = Map.new()
    var writable: Bool = true
    var next_error: Option[fs.FsErr] = none

    weave {
        provide folder = self
    }

    /// 事先放一个文本文件，已经有的换掉。
    /// path: 路径，例如 `2025/说明.txt`
    /// body: 内容
    tool put(path: String, body: String) {
        put_file(path: path, data: body.bytes())
    }

    /// 事先放一个文件，内容是字节。
    /// path: 路径，例如 `2025/海边.jpg`
    /// data: 内容
    tool put_bytes(path: String, data: Bytes) {
        put_file(path: path, data: data)
    }

    /// 一个文件现在的内容，当作文本。没有这个文件时是 `none`。
    /// path: 路径
    tool content(path: String) -> Option[String] {
        const node = nodes.get(path)?
        return some(text.decode_lossy(node.data?))
    }

    /// 现在所有文件的路径，按顺序排好，不包括文件夹。
    tool paths() -> List[String] {
        return nodes.keys().filter(|p| is_file(p)).sorted()
    }

    /// 从现在起用户只放行了读。
    tool read_only() {
        set writable = false
    }

    /// 下一次读写失败，用来测出错时怎么办。
    /// why: 失败的原因，例如 `fs.FsErr.busy("a.txt")`
    tool fail_next(why: fs.FsErr) {
        set next_error = copy(some(why))
    }

    fn put_file(path: String, data: Bytes) {
        match store(path: path, data: data) {
            ok(_) => {}
            err(e) => fail("cannot put \{path} into the fake folder: \{e}")
        }
    }

    fn is_file(path: String) -> Bool {
        return match nodes.get(path) {
            some(n) => n.data.is_some()
            none => false
        }
    }

    fn is_folder(path: String) -> Bool {
        return match nodes.get(path) {
            some(n) => n.data.is_none()
            none => path.is_empty()
        }
    }

    /// 取出 `fail_next` 放的错误。
    fn planned() -> Result[Unit, fs.FsErr] {
        const e = copy(next_error) else {
            return ok(())
        }
        set next_error = none
        return err(e)
    }

    fn entry(path: String) -> Result[fs.Entry, fs.FsErr] {
        if path.is_empty() {
            return ok(fs.Entry { path: path, is_folder: true, size: 0, modified: time.now() })
        }
        const n = nodes.get(path) else {
            return err(fs.FsErr.missing(path))
        }
        const size = match n.data {
            some(d) => d.len()
            none => 0
        }
        return ok(
            fs.Entry { path: path, is_folder: n.data.is_none(), size: size, modified: n.modified },
        )
    }

    /// 新建这个文件夹和上面还没有的。
    fn make_all(path: String) -> Result[Unit, fs.FsErr] {
        var here = ""
        if path.is_empty() {
            return ok(())
        }
        for part in path.split("/") {
            set here = fs.join(folder: here, name: part)
            if is_file(here) {
                return err(fs.FsErr.wrong_kind(path))
            }
            if not is_folder(here) {
                set_node(path: here, data: none)
            }
        }
        return ok(())
    }

    fn store(path: String, data: Bytes) -> Result[Unit, fs.FsErr] {
        check_path(path)?
        if data.len() > max_whole {
            return err(fs.FsErr.too_large(path))
        }
        if is_folder(path) or make_all(above(path)).is_err() {
            return err(fs.FsErr.wrong_kind(path))
        }
        set_node(path: path, data: some(data))
        return ok(())
    }

    fn set_node(path: String, data: Option[Bytes]) {
        nodes.insert(key: copy(path), value: copy(Node { data: data, modified: time.now() }))
    }

    fn bytes_of(path: String) -> Result[Bytes, fs.FsErr] {
        check_path(path)?
        planned()?
        const n = nodes.get(path) else {
            return err(fs.FsErr.missing(path))
        }
        const data = n.data else {
            return err(fs.FsErr.wrong_kind(path))
        }
        return ok(data)
    }

    /// 改动以前先看路径能不能用、用户放行了写没有。
    fn check_change(path: String) -> Result[Unit, fs.FsErr] {
        check_path(path)?
        if not writable {
            return err(fs.FsErr.denied(path))
        }
        return planned()
    }

    fn place() -> String {
        return "C:\\fake-folder"
    }

    fn can_write() -> Bool {
        return writable
    }

    fn list(path: String) -> Result[List[fs.Entry], fs.FsErr] {
        if not path.is_empty() {
            check_path(path)?
        }
        planned()?
        if is_file(path) {
            return err(fs.FsErr.wrong_kind(path))
        }
        if not is_folder(path) {
            return err(fs.FsErr.missing(path))
        }
        var found: List[fs.Entry] = []
        for p in nodes.keys().filter(|p| above(p) == path).sorted() {
            found.push(entry(p)?)
        }
        return ok(found)
    }

    fn about(path: String) -> Result[fs.Entry, fs.FsErr] {
        if not path.is_empty() {
            check_path(path)?
        }
        planned()?
        return entry(path)
    }

    fn read_text(path: String) -> Result[String, fs.FsErr] {
        const data = bytes_of(path)?
        if data.len() > max_whole {
            return err(fs.FsErr.too_large(path))
        }
        const all = text.decode(data) else {
            return err(fs.FsErr.not_text(path))
        }
        if all.starts_with("\u{feff}") {
            return ok(text.slice(s: all, start: 1, end: all.chars().len()))
        }
        return ok(all)
    }

    fn read(path: String, start: I64, len: I64) -> Result[Bytes, fs.FsErr] {
        if start < 0 or len < 0 {
            fail("start and len cannot be negative when reading \{path}")
        }
        const data = bytes_of(path)?
        if len > max_part {
            return err(fs.FsErr.too_large(path))
        }
        const from_here = data.slice(start: start, end: data.len())
        return ok(from_here.slice(start: 0, end: len))
    }

    fn write(path: String, data: Bytes) -> Result[Unit, fs.FsErr] uses fire {
        check_change(path)?
        return store(path: path, data: data)
    }

    fn append(path: String, data: Bytes) -> Result[Unit, fs.FsErr] uses fire {
        check_change(path)?
        if data.len() > max_whole {
            return err(fs.FsErr.too_large(path))
        }
        if is_file(path) {
            const old = bytes_of(path)?
            set_node(path: path, data: some(Bytes.join([old, data])))
            return ok(())
        }
        return store(path: path, data: data)
    }

    fn make_folder(path: String) -> Result[Unit, fs.FsErr] uses fire {
        if not path.is_empty() {
            check_change(path)?
        }
        return make_all(path)
    }

    fn rename(path: String, to: String) -> Result[Unit, fs.FsErr] uses fire {
        check_path(to)?
        check_change(path)?
        if to.starts_with("\{path}/") {
            return err(fs.FsErr.bad_path(to))
        }
        if not nodes.contains(path) {
            return err(fs.FsErr.missing(path))
        }
        if path == to {
            return ok(())
        }
        if nodes.contains(to) {
            return err(fs.FsErr.exists(to))
        }
        if make_all(above(to)).is_err() {
            return err(fs.FsErr.wrong_kind(to))
        }
        for p in inside(path) {
            const node = copy(nodes.get(p)) else {
                continue
            }
            const rest = text.slice(s: p, start: path.chars().len(), end: p.chars().len())
            nodes.insert(key: copy("\{to}\{rest}"), value: copy(node))
            nodes.remove(p)
        }
        return ok(())
    }

    fn remove(path: String) -> Result[Unit, fs.FsErr] uses fire {
        check_change(path)?
        if not nodes.contains(path) {
            return err(fs.FsErr.missing(path))
        }
        for p in inside(path) {
            nodes.remove(p)
        }
        return ok(())
    }

    /// 它自己和里面的一切。
    fn inside(path: String) -> List[String] {
        return nodes.keys().filter(|p| p == path or p.starts_with("\{path}/"))
    }
}

/// `read_text`、`write`、`append` 一次最多多少字节。
const max_whole: I64 = 16_777_216
/// `read` 一次最多多少字节。
const max_part: I64 = 4_194_304

/// 它在哪个文件夹里，最外面的是空字符串。
fn above(path: String) -> String {
    const parts = path.split("/")
    var folder = ""
    for i in 0..parts.len() - 1 {
        set folder = fs.join(folder: folder, name: parts[i])
    }
    return folder
}

/// 路径的写法对不对，是不是不给看的（fs.md 第 3 节）。
fn check_path(path: String) -> Result[Unit, fs.FsErr] {
    const parts = path.split("/")
    if not parts.all(|p| is_name(p)) {
        return err(fs.FsErr.bad_path(path))
    }
    if parts.any(|p| p.starts_with(".")) {
        return err(fs.FsErr.denied(path))
    }
    return ok(())
}

/// 两个系统上都能用的名字。
fn is_name(part: String) -> Bool {
    const strange = part.chars().any(
        |c| text.code(c) < 32 or text.code(c) == 127,
    ) or part.contains("\\") or part.contains(":")
    if part.is_empty() or strange or part.ends_with(".") or part.ends_with(" ") {
        return false
    }
    const stem = part.split(".").get(0).unwrap_or("").trim().upper()
    if ["CON", "PRN", "AUX", "NUL"].contains(stem) {
        return false
    }
    const port = stem.starts_with("COM") or stem.starts_with("LPT")
    return not (
        port
        and stem.len() == 4
        and text.parse_int(text.slice(s: stem, start: 3, end: 4)).unwrap_or(0) > 0
    )
}

/// 用内存文件夹提供 system.Folder。先 weave testing.FakeFolder as storage。
/// 用 storage 的工具布置文件，用本线的 fail_next 注入一次结构化错误。
strand FakeSystemFolder @1 {
    need storage: fs.Folder@1

    /// 供被测线使用的文件夹。
    give folder: system.Folder@1

    var next_error: Option[system.SystemErr] = none

    weave {
        provide folder = self
    }

    /// 下一次文件操作直接返回指定的错误，不访问下层文件夹。再次设置会替换上一次。
    /// why: 要交付的完整错误，包括模拟的域、码和完成量
    tool fail_next(why: system.SystemErr) {
        set next_error = copy(some(why))
    }

    fn planned() -> Result[Unit, system.SystemErr] {
        const e = copy(next_error) else {
            return ok(())
        }
        set next_error = none
        return err(e)
    }

    fn place() -> String {
        return storage.place()
    }

    fn can_write() -> Bool {
        return storage.can_write()
    }

    fn list(path: String) -> Result[List[fs.Entry], system.SystemErr] {
        planned()?
        const result = storage.list(path)
        return folder_result(operation: "fs.list", result: result)
    }

    fn about(path: String) -> Result[fs.Entry, system.SystemErr] {
        planned()?
        const result = storage.about(path)
        return folder_result(operation: "fs.about", result: result)
    }

    fn read_text(path: String) -> Result[String, system.SystemErr] {
        planned()?
        const result = storage.read_text(path)
        return folder_result(operation: "fs.read_text", result: result)
    }

    fn read(path: String, start: I64, len: I64) -> Result[Bytes, system.SystemErr] {
        if start < 0 or len < 0 {
            fail("start and len cannot be negative when reading \{path}")
        }
        planned()?
        const result = storage.read(path: path, start: start, len: len)
        return folder_result(operation: "fs.read", result: result)
    }

    fn write(path: String, data: Bytes) -> Result[Unit, system.SystemErr] uses fire {
        planned()?
        const result = fire storage.write(path: path, data: data)
            compensate none
        return folder_result(operation: "fs.write", result: result)
    }

    fn append(path: String, data: Bytes) -> Result[Unit, system.SystemErr] uses fire {
        planned()?
        const result = fire storage.append(path: path, data: data)
            compensate none
        return folder_result(operation: "fs.append", result: result)
    }

    fn make_folder(path: String) -> Result[Unit, system.SystemErr] uses fire {
        planned()?
        const result = fire storage.make_folder(path)
            compensate none
        return folder_result(operation: "fs.make_folder", result: result)
    }

    fn rename(path: String, to: String) -> Result[Unit, system.SystemErr] uses fire {
        planned()?
        const result = fire storage.rename(path: path, to: to)
            compensate none
        return folder_result(operation: "fs.rename", result: result)
    }

    fn remove(path: String) -> Result[Unit, system.SystemErr] uses fire {
        planned()?
        const result = fire storage.remove(path)
            compensate none
        return folder_result(operation: "fs.remove", result: result)
    }
}

// 下层文件夹只给出了 FsErr，不能从中生成虚构的系统码。
fn folder_result[T](operation: String, result: Result[T, fs.FsErr]) -> Result[T, system.SystemErr] {
    return match result {
        ok(value) => ok(value)
        err(error) => err(system.from_fs(operation: operation, error: error))
    }
}

/// 假的程序：不运行任何东西，按顺序给出事先准备好的结果。
/// 被测的线把这个依赖叫 `git` 时，写 `weave testing.FakeProgram as git`。
strand FakeProgram @1 {
    /// 这个程序。
    give program: process.Program@1

    var results: List[Result[process.Output, process.ProcessErr]] = []
    var seen: List[process.Call] = []

    weave {
        provide program = self
    }

    /// 准备下一次运行的结果：成功，标准输出是这些字。可以多次准备，按顺序用。
    /// out: 标准输出
    tool answer(out: String) {
        results.push(
            copy(ok(process.Output { code: 0, out: out.bytes(), err: "".bytes(), is_cut: false })),
        )
    }

    /// 准备下一次运行的结果：程序自己说失败。
    /// code: 退出码，不是 0
    /// message: 标准错误
    tool answer_failure(code: I32, message: String) {
        results.push(
            copy(
                ok(
                    process.Output {
                        code: code,
                        out: "".bytes(),
                        err: message.bytes(),
                        is_cut: false,
                    },
                ),
            ),
        )
    }

    /// 准备下一次运行的结果：没有运行成。
    /// why: 原因，例如 `process.ProcessErr.timeout`
    tool fail_next(why: process.ProcessErr) {
        results.push(copy(err(why)))
    }

    /// 每次运行收到的参数、文件夹和输入，按先后。
    tool calls() -> List[process.Call] {
        return seen
    }

    fn place() -> String {
        return "C:\\fake-program.exe"
    }

    fn run(call: process.Call) -> Result[process.Output, process.ProcessErr] uses fire {
        seen.push(copy(call))
        return results.remove(0).unwrap_or(
            err(process.ProcessErr.failed("the test has no result ready for run \{seen.len()}")),
        )
    }
}

/// 假的终端：输入是事先准备好的字，写出来的都记着。
/// 被测的线把这个依赖叫 `term` 时，写 `weave testing.FakeTerminal`。
strand FakeTerminal @1 {
    /// 这个终端。
    give term: cli.Terminal@1

    var input: Bytes = Bytes.of([])
    var shown: List[Bytes] = []
    var wrong: List[String] = []
    var is_screen: Bool = false

    weave {
        provide term = self
    }

    /// 准备输入，接在已经准备的后面。用完以后再读就是结束。
    /// s: 输入的字，换行写 `\n`
    tool type_in(s: String) {
        set input = copy(Bytes.join([input, s.bytes()]))
    }

    /// 从现在起，标准输出是终端。
    tool be_terminal() {
        set is_screen = true
    }

    /// 写到标准输出的字，从头到现在。
    tool output() -> String {
        return text.decode_lossy(Bytes.join(shown))
    }

    /// 写到标准输出的字节，从头到现在。
    tool output_bytes() -> Bytes {
        return Bytes.join(shown)
    }

    /// 写到标准错误的字，从头到现在。
    tool errors() -> String {
        return text.join(parts: wrong, sep: "")
    }

    fn print(s: String) {
        shown.push(copy(s.bytes()))
    }

    fn print_error(s: String) {
        wrong.push(copy(s))
    }

    fn write(data: Bytes) {
        shown.push(copy(data))
    }

    fn read_line() -> Option[String] {
        if input.is_empty() {
            return none
        }
        const at = input.find("\n".bytes()).unwrap_or(input.len())
        const line = text.decode_lossy(take(at))
        take(1)
        return some(text.strip_suffix(s: line, suffix: "\r").unwrap_or(line))
    }

    fn read(max: I64) -> Bytes {
        return take(max)
    }

    fn is_terminal() -> Bool {
        return is_screen
    }

    /// 拿走开头的几个字节。
    fn take(n: I64) -> Bytes {
        const head = input.slice(start: 0, end: n)
        set input = copy(input.slice(start: n, end: input.len()))
        return head
    }
}

/// 按准备顺序交付程序结果和失败，不启动任何进程。
strand FakeSystemProgram @1 {
    /// 提供结构化结果的程序。
    give program: system.Program@1

    var results: List[Result[system.ProcessOutput, system.ProcessFailure]] = []
    var seen: List[process.Call] = []

    weave {
        provide program = self
    }

    /// 排入一次程序结果，可以指定退出码、信号终止和两路截断。
    /// output: 模拟的结果
    tool answer(output: system.ProcessOutput) {
        results.push(copy(ok(output)))
    }

    /// 排入一次调用失败，保留所有字段。
    /// why: 模拟的失败
    tool fail_next(why: system.ProcessFailure) {
        results.push(copy(err(why)))
    }

    /// 按调用顺序查看收到的参数。
    tool calls() -> List[process.Call] {
        return seen
    }

    fn place() -> String {
        return "fake-program"
    }

    fn run(call: process.Call) -> Result[system.ProcessOutput, system.ProcessFailure] uses fire {
        seen.push(copy(call))
        return results.remove(0).unwrap_or(
            err(
                system.ProcessFailure {
                    cause: system.SystemErr {
                        operation: "process.run",
                        origin: system.Origin.library,
                        kind: system.ErrorKind.other("unplanned"),
                        raw: system.RawCode.absent,
                        progress: system.Progress.not_applicable,
                        outcome_known: true,
                        retry: system.Retry.no,
                    },
                    phase: system.ProcessPhase.request,
                    state: system.ProcessState.not_started,
                },
            ),
        )
    }
}

/// 假的网络里准备好的一条。
record Answer {
    part: String
    result: Result[net.Response, net.NetErr]
}

/// 假的网络：不联网，按网址给出事先准备好的回答，没有准备的是 `refused`。
/// 被测的线把这个依赖叫 `web` 时，写 `weave testing.FakeHttp as web`。
strand FakeHttp @1 {
    /// 这个网络。
    give http: net.Http@1

    var answers: List[Answer] = []
    var seen: List[net.Request] = []
    var pause: Duration = 0s

    weave {
        provide http = self
    }

    /// 网址里有 `part` 的请求都这样回答。几条都对得上时用后准备的。
    /// part: 网址里的一段，例如 `/weather`；空字符串对得上所有的
    /// res: 回答，例如 `net.Response.of_json("{}")`
    tool answer(part: String, res: net.Response) {
        answers.push(copy(Answer { part: part, result: ok(res) }))
    }

    /// 网址里有 `part` 的请求都失败。
    /// part: 网址里的一段
    /// why: 原因，例如 `net.NetErr.timeout`
    tool refuse(part: String, why: net.NetErr) {
        answers.push(copy(Answer { part: part, result: err(why) }))
    }

    /// 每个回答都要等这么久。比请求的时限还久时，到了时限就是 `timeout`。
    /// by: 多久
    tool slow_down(by: Duration) {
        set pause = by
    }

    /// 收到过的请求，按先后。key 的地方是占位符，看不到内容。
    tool requests() -> List[net.Request] {
        return seen
    }

    fn reply(req: net.Request) -> Result[net.Response, net.NetErr] {
        seen.push(copy(req))
        var found: Result[net.Response, net.NetErr] = err(net.NetErr.refused)
        for a in answers {
            if req.url.contains(a.part) {
                set found = copy(a.result)
            }
        }
        if pause > req.timeout {
            wait req.timeout
            return err(net.NetErr.timeout)
        }
        if pause > 0s {
            wait pause
        }
        return found
    }

    fn get(url: String) -> Result[net.Response, net.NetErr] {
        return reply(net.Request.get(url))
    }

    fn read(req: net.Request) -> Result[net.Response, net.NetErr] {
        if req.method != net.Method.get and req.method != net.Method.head {
            return err(net.NetErr.not_read)
        }
        return reply(req)
    }

    fn send(req: net.Request) -> Result[net.Response, net.NetErr] uses fire {
        return reply(req)
    }
}

/// 假的边收边读里准备好的一条。
record LiveAnswer {
    part: String
    opened: Result[net.Opened, net.NetErr]
    parts: List[Bytes]
    /// 收完这些以后断开的原因，没有时是正常收完。
    broken: Option[net.NetErr]
}

/// 一个打开着的回答。
record LiveOne {
    parts: List[Bytes]
    broken: Option[net.NetErr]
    timeout: Duration
    is_open: Bool
}

/// 假的边收边读：不联网，按网址把事先准备好的正文一块一块给出来，没有准备的是 `refused`。
/// 被测的线把这个依赖叫 `model` 时，写 `weave testing.FakeLive as model`。
strand FakeLive @1 {
    /// 这个网络。
    give live: net.Live@1

    var answers: List[LiveAnswer] = []
    var streams: List[LiveOne] = []
    var seen: List[net.Request] = []
    var pause: Duration = 0s

    weave {
        provide live = self
    }

    /// 网址里有 `part` 的请求都这样回答：状态码 200，正文分成这几块来。几条都对得上时用后准备的。
    /// part: 网址里的一段；空字符串对得上所有的
    /// chunks: 一块一块的正文，例如 `["data: 你\n\n", "data: 好\n\n"]`
    tool answer(part: String, chunks: List[String]) {
        plan(
            part: part,
            res: net.Response.of_text(""),
            parts: chunks.map(|c| c.bytes()),
            broken: none,
        )
    }

    /// 同 `answer`，正文是字节，用来测断在一个汉字中间。
    /// part: 网址里的一段
    /// chunks: 一块一块的正文
    tool answer_bytes(part: String, chunks: List[Bytes]) {
        plan(part: part, res: net.Response.of_text(""), parts: chunks, broken: none)
    }

    /// 网址里有 `part` 的请求得到这个回答，正文一块给完。用来测状态码不是 200 的时候。
    /// part: 网址里的一段
    /// res: 回答，例如 `net.Response.empty(429)`
    tool answer_with(part: String, res: net.Response) {
        var parts: List[Bytes] = []
        if res.body.len() > 0 {
            parts.push(res.body)
        }
        plan(part: part, res: res, parts: parts, broken: none)
    }

    /// 给出这几块以后就断开。
    /// part: 网址里的一段
    /// chunks: 断开以前收到的
    /// why: 原因，例如 `net.NetErr.closed`
    tool break_off(part: String, chunks: List[String], why: net.NetErr) {
        plan(
            part: part,
            res: net.Response.of_text(""),
            parts: chunks.map(|c| c.bytes()),
            broken: some(why),
        )
    }

    /// 网址里有 `part` 的请求连不上。
    /// part: 网址里的一段
    /// why: 原因，例如 `net.NetErr.timeout`
    tool refuse(part: String, why: net.NetErr) {
        answers.push(copy(LiveAnswer { part: part, opened: err(why), parts: [], broken: none }))
    }

    /// 每一块都要等这么久才来。比请求的时限还久时，到了时限就是 `timeout`。
    /// by: 多久
    tool slow_down(by: Duration) {
        set pause = by
    }

    /// 收到过的请求，按先后。key 的地方是占位符，看不到内容。
    tool requests() -> List[net.Request] {
        return seen
    }

    fn plan(part: String, res: net.Response, parts: List[Bytes], broken: Option[net.NetErr]) {
        const opened = net.Opened { id: net.LiveId(0), status: res.status, headers: res.headers }
        answers.push(
            copy(LiveAnswer { part: part, opened: ok(opened), parts: parts, broken: broken }),
        )
    }

    fn start(req: net.Request) -> Result[net.Opened, net.NetErr] {
        seen.push(copy(req))
        var found: Option[LiveAnswer] = none
        for a in answers {
            if req.url.contains(a.part) {
                set found = copy(some(a))
            }
        }
        const a = found else {
            return err(net.NetErr.refused)
        }
        const o = a.opened?
        streams.push(
            copy(LiveOne { parts: a.parts, broken: a.broken, timeout: req.timeout, is_open: true }),
        )
        return ok(
            net.Opened { id: net.LiveId(streams.len()), status: o.status, headers: o.headers },
        )
    }

    fn open(req: net.Request) -> Result[net.Opened, net.NetErr] {
        if req.method != net.Method.get {
            return err(net.NetErr.not_read)
        }
        return start(req)
    }

    fn open_send(req: net.Request) -> Result[net.Opened, net.NetErr] uses fire {
        return start(req)
    }

    fn next(id: net.LiveId) -> Result[Option[Bytes], net.NetErr] {
        const at = place(id)?
        const limit = streams[at].timeout
        if pause > limit {
            wait limit
            return err(net.NetErr.timeout)
        }
        if pause > 0s {
            wait pause
        }
        place(id)?
        const part = copy(streams[at].parts.remove(0))
        if part.is_some() {
            return ok(part)
        }
        return match streams[at].broken {
            some(why) => err(why)
            none => ok(none)
        }
    }

    fn close(id: net.LiveId) {
        match place(id) {
            ok(at) => {
                set streams[at].is_open = false
            }
            err(_) => {}
        }
    }

    /// 这个编号在 `streams` 的哪里。没有打开过、已经关掉的是 `closed`。
    fn place(id: net.LiveId) -> Result[I64, net.NetErr] {
        for i in 0..streams.len() {
            if net.LiveId(i + 1) == id and streams[i].is_open {
                return ok(i)
            }
        }
        return err(net.NetErr.closed)
    }
}

record Inbox {
    id: system.ChannelId
    capacity: I64
    closed: Bool
    items: List[Bytes]
}

record EventGroup {
    id: system.GroupId
    stopped: Bool
    cursor: I64
}

record Selection {
    id: system.WaitId
    owner: system.GroupId
    sources: List[system.ChannelId]
    deadline: I64
    outcome: Option[system.WaitEnd]
}

fn event_error(op: String, kind: system.ErrorKind) -> system.SystemErr {
    const retry = match kind {
        would_block => system.Retry.when_ready
        busy => system.Retry.when_ready
        _ => system.Retry.no
    }
    return system.SystemErr {
        operation: "events.\{op}",
        origin: system.Origin.library,
        kind: kind,
        raw: system.RawCode.absent,
        progress: system.Progress.not_applicable,
        outcome_known: true,
        retry: retry,
    }
}

/// 离线消息、等待任务和单调时钟。只有 advance 改变时间。
strand FakeEvents @1 {
    /// 用虚拟毫秒时钟调度消息和等待。
    give events: system.Events@1
    var clock: I64 = 0
    var serial: I64 = 0
    var boxes: List[Inbox] = []
    var groups: List[EventGroup] = []
    var jobs: List[Selection] = []

    weave {
        provide events = self
    }

    fn allocate(op: String) -> Result[I64, system.SystemErr] {
        if serial == 9223372036854775807 {
            return err(event_error(op: op, kind: system.ErrorKind.too_large))
        }
        set serial = serial + 1
        return ok(serial)
    }

    fn box_at(id: system.ChannelId, op: String) -> Result[I64, system.SystemErr] {
        var i = 0
        while i < boxes.len() {
            if boxes[i].id == id {
                return ok(i)
            }
            set i = i + 1
        }
        return err(event_error(op: op, kind: system.ErrorKind.invalid_state))
    }

    fn group_at(id: system.GroupId, op: String) -> Result[I64, system.SystemErr] {
        var i = 0
        while i < groups.len() {
            if groups[i].id == id {
                return ok(i)
            }
            set i = i + 1
        }
        return err(event_error(op: op, kind: system.ErrorKind.invalid_state))
    }

    fn job_at(id: system.WaitId, op: String) -> Result[I64, system.SystemErr] {
        var i = 0
        while i < jobs.len() {
            if jobs[i].id == id {
                return ok(i)
            }
            set i = i + 1
        }
        return err(event_error(op: op, kind: system.ErrorKind.invalid_state))
    }

    // 只从 pending 变为终态。每个调用内无等待点，按登记顺序分配消息。
    fn settle() {
        var i = 0
        while i < jobs.len() {
            if jobs[i].outcome.is_none() {
                if clock >= jobs[i].deadline {
                    set jobs[i].outcome = copy(some(system.WaitEnd.expired))
                } else {
                    choose(i)
                }
            }
            set i = i + 1
        }
    }

    fn choose(i: I64) {
        const g = group_at(id: jobs[i].owner, op: "select") else {
            return
        }
        const n = jobs[i].sources.len()
        var j = 0
        while j < n {
            const slot = (groups[g].cursor + j) % n
            const id = jobs[i].sources[slot]
            const b = box_at(id: id, op: "select") else {
                return
            }
            if boxes[b].items.len() > 0 {
                const data = copy(boxes[b].items.remove(0)) else {
                    return
                }
                set jobs[i].outcome = copy(some(system.WaitEnd.message(channel: id, data: data)))
            } else if boxes[b].closed {
                set jobs[i].outcome = copy(some(system.WaitEnd.drained(id)))
            }
            if jobs[i].outcome.is_some() {
                set groups[g].cursor = (slot + 1) % n
                return
            }
            set j = j + 1
        }
    }

    fn now_ms() -> I64 {
        return clock
    }

    /// 向前移动虚拟时间，零也合法。
    /// delta: 毫秒数
    tool advance(delta: I64) -> Result[I64, system.SystemErr] {
        if delta < 0 or delta > 9223372036854775807 - clock {
            return err(event_error(op: "advance", kind: system.ErrorKind.invalid_position))
        }
        set clock = clock + delta
        settle()
        return ok(clock)
    }

    /// 注入一次底层故障。返回是否赢得此次等待的终态。
    /// id: 等待编号
    /// cause: 原始失败
    tool fail(id: system.WaitId, cause: system.SystemErr) -> Result[Bool, system.SystemErr] {
        const i = job_at(id: id, op: "fail")?
        if jobs[i].outcome.is_some() {
            return ok(false)
        }
        set jobs[i].outcome = copy(some(system.WaitEnd.failed(cause)))
        return ok(true)
    }

    fn channel(capacity: I64) -> Result[system.ChannelId, system.SystemErr] {
        if capacity < 1 or capacity > 64 {
            return err(event_error(op: "channel", kind: system.ErrorKind.invalid_capacity))
        }
        if boxes.len() >= 16 {
            return err(event_error(op: "channel", kind: system.ErrorKind.busy))
        }
        const id = system.ChannelId(allocate("channel")?)
        boxes.push(copy(Inbox { id: id, capacity: capacity, closed: false, items: [] }))
        return ok(id)
    }

    fn send(id: system.ChannelId, data: Bytes) -> Result[Unit, system.SystemErr] {
        const i = box_at(id: id, op: "send")?
        if boxes[i].closed {
            return err(event_error(op: "send", kind: system.ErrorKind.closed))
        }
        if data.len() > 4096 {
            return err(event_error(op: "send", kind: system.ErrorKind.too_large))
        }
        if boxes[i].items.len() >= boxes[i].capacity {
            return err(event_error(op: "send", kind: system.ErrorKind.would_block))
        }
        boxes[i].items.push(copy(data))
        settle()
        return ok(())
    }

    fn close(id: system.ChannelId) -> Result[Unit, system.SystemErr] {
        const i = box_at(id: id, op: "close")?
        set boxes[i].closed = true
        settle()
        return ok(())
    }

    fn release(id: system.ChannelId) -> Result[Unit, system.SystemErr] {
        const i = box_at(id: id, op: "release")?
        if not boxes[i].closed or boxes[i].items.len() > 0 {
            return err(event_error(op: "release", kind: system.ErrorKind.busy))
        }
        boxes.remove(i)
        return ok(())
    }

    fn group() -> Result[system.GroupId, system.SystemErr] {
        if groups.len() >= 16 {
            return err(event_error(op: "group", kind: system.ErrorKind.busy))
        }
        const id = system.GroupId(allocate("group")?)
        groups.push(EventGroup { id: id, stopped: false, cursor: 0 })
        return ok(id)
    }

    fn select(
        owner: system.GroupId,
        sources: List[system.ChannelId],
        deadline: I64,
    ) -> Result[system.WaitId, system.SystemErr] {
        const g = group_at(id: owner, op: "select")?
        if groups[g].stopped {
            return err(event_error(op: "select", kind: system.ErrorKind.closed))
        }
        if deadline < 0 {
            return err(event_error(op: "select", kind: system.ErrorKind.invalid_position))
        }
        if sources.len() < 1 or sources.len() > 16 {
            return err(event_error(op: "select", kind: system.ErrorKind.invalid_length))
        }
        var seen: List[system.ChannelId] = []
        for source in sources {
            box_at(id: source, op: "select")?
            for prev in seen {
                if source == prev {
                    return err(event_error(op: "select", kind: system.ErrorKind.invalid_state))
                }
            }
            seen.push(source)
        }
        if jobs.len() >= 64 {
            return err(event_error(op: "select", kind: system.ErrorKind.busy))
        }
        const id = system.WaitId(allocate("select")?)
        jobs.push(
            copy(
                Selection {
                    id: id,
                    owner: owner,
                    sources: sources,
                    deadline: deadline,
                    outcome: none,
                },
            ),
        )
        settle()
        return ok(id)
    }

    fn take(id: system.WaitId) -> Result[Option[system.WaitEnd], system.SystemErr] {
        const i = job_at(id: id, op: "take")?
        const result = copy(jobs[i].outcome)
        if result.is_some() {
            jobs.remove(i)
        }
        return ok(result)
    }

    fn cancel(id: system.WaitId) -> Result[Bool, system.SystemErr] {
        const i = job_at(id: id, op: "cancel")?
        if jobs[i].outcome.is_some() {
            return ok(false)
        }
        set jobs[i].outcome = copy(some(system.WaitEnd.cancelled))
        return ok(true)
    }

    fn stop(owner: system.GroupId) -> Result[I64, system.SystemErr] {
        const g = group_at(id: owner, op: "stop")?
        set groups[g].stopped = true
        var count = 0
        var i = 0
        while i < jobs.len() {
            if jobs[i].owner == owner and jobs[i].outcome.is_none() {
                set jobs[i].outcome = copy(some(system.WaitEnd.cancelled))
                set count = count + 1
            }
            set i = i + 1
        }
        return ok(count)
    }

    fn finish(owner: system.GroupId) -> Result[Unit, system.SystemErr] {
        const g = group_at(id: owner, op: "finish")?
        for job in jobs {
            if job.owner == owner {
                return err(event_error(op: "finish", kind: system.ErrorKind.busy))
            }
        }
        groups.remove(g)
        return ok(())
    }
}
