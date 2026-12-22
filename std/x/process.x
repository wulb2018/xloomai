// 标准库 std.process：运行用户放行的程序（spec/fs.md 第 5 节）。
//
// 这里只有接口和类型。`Program` 由宿主提供：线写 `need git: std.process.Program@1`，用户放行哪个程序，
// 这个依赖就是哪个程序。线不能运行别的。

/// 怎样运行一次。用 `Call.of` 构造，再改要改的。
pub record Call {
    /// 参数，一项一个，原样交给程序，不经过命令行，不用加引号。
    args: List[String]
    /// 在哪个文件夹里运行，完整路径，要是用户放行给这根线的 `fs.Folder` 或者它里面的。没有值时是一个空的临时文件夹。
    folder: Option[String]
    /// 从标准输入给它的内容。
    input: Bytes
    /// 最多运行多久，超过就结束它。
    limit: Duration
}

/// 运行的结果。
pub record Output {
    /// 退出码，一般 0 是成功。
    code: I32
    /// 标准输出。
    out: Bytes
    /// 标准错误。
    err: Bytes
    /// 输出太多，后面的没有留下。
    is_cut: Bool
}

/// 没有做成的原因。程序自己说失败（退出码不是 0）不在这里。
pub choice ProcessErr {
    /// `folder` 不是放行给这根线的，或者系统不让运行。
    denied(reason: String)
    /// 超过了时限，已经结束它。
    timeout
    /// 别的原因，例如程序已经被删掉。
    failed(reason: String)
}

/// 用户放行的一个程序，由宿主提供（fs.md 第 5 节）。
pub interface Program @1 {
    /// 它在电脑上的完整路径，给用户看。
    fn place() -> String
    /// 运行一次，等它结束。
    /// call: 参数、文件夹、输入和时限
    fn run(call: Call) -> Result[Output, ProcessErr] uses fire
}

/// 带这些参数运行一次，没有输入，最多一分钟。
/// args: 参数
pub fn Call.of(args: List[String]) -> Call {
    return Call { args: args, folder: none, input: "".bytes(), limit: 1min }
}

/// 退出码是 0。
pub fn (o: Output) is_ok() -> Bool {
    return o.code == 0
}
