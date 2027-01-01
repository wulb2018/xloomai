// 标准库 std.project：读写、检查、编译一个 X 项目（spec/project.md）。
//
// 这里只有接口和类型。`Project` 由宿主提供：线写 `need app: std.project.Project@1`，宿主启动时指明
// 哪根线能用、对应哪个目录。线只能碰这个目录里的源码，不能启动别的程序。

/// 项目里的一个文件。
pub record Entry {
    /// 路径，相对于项目目录，用 `/` 分隔，例如 `shop/cart.x`。
    path: String
    /// 字节数。
    size: I64
    /// 内容的版本，内容相同版本就相同。
    rev: String
}

/// 一个文件的内容。
pub record Source {
    /// 全文，换行都是 `\n`。写回去时保持文件原来的换行。
    text: String
    /// 内容的版本，写回去时要带上。
    rev: String
}

/// 对一个文件的改动。用 `Change.create`、`Change.edit`、`Change.remove` 构造。
pub record Change {
    /// 路径，写法同 `Entry.path`。
    path: String
    /// 新的全文；没有值时删掉这个文件。
    text: Option[String]
    /// 改动依据的版本；没有值表示这个文件现在应该还不存在。
    base: Option[String]
}

/// 能直接套用的修改：把第 `line` 行第 `col` 个字符起的 `len` 个字符换成 `replace`。
pub record Fix {
    /// 行号，从 1 开始。
    line: U32
    /// 列号，从 1 开始，按字符数。
    col: U32
    /// 换掉几个字符，可以是 0。
    len: U32
    /// 换成的文字。
    replace: String
}

/// 编译器报告的一个问题（diagnostics.md）。
pub record Problem {
    /// 文件，写法同 `Entry.path`。
    file: String
    /// 行号，从 1 开始。
    line: U32
    /// 列号，从 1 开始，按字符数。
    col: U32
    /// 诊断码，例如 `X0320`。
    code: String
    /// 是不是警告。警告不妨碍编译。
    warning: Bool
    /// 说明。
    message: String
    /// 怎么改。
    hint: Option[String]
    /// 能直接套用的修改。
    fix: Option[Fix]
}

/// 一个没有通过的测试。
pub record Failure {
    /// 测试的名字。
    name: String
    /// 测试所在的文件，写法同 `Entry.path`。
    file: String
    /// 行号，从 1 开始。
    line: U32
    /// 哪里不对：不成立的 `expect` 和各个值、断线的原因、日志等，和 `x test` 显示的一样。
    text: String
}

/// 一次测试的结果。
pub record Tested {
    /// 编译器报告的问题。有错误时没有运行测试。
    problems: List[Problem]
    /// 通过了几个。
    passed: I64
    /// 没有通过的，包括没能运行的。
    failures: List[Failure]
}

/// 编译出来的一根线。
pub record Image {
    /// 线的全名，例如 `shop.Cart`。
    name: String
    /// 镜像，可以直接交给 `reweave`（types.md 8.6、8.7）。
    path: String
}

/// 一次编译的结果。
pub record Built {
    /// 编译器报告的问题。有错误时没有镜像。
    problems: List[Problem]
    /// 每根线一个，按全名排序。
    images: List[Image]
}

/// 没有做成的原因。源码写错、测试没通过不在这里，它们是结果的一部分。
pub choice ProjectErr {
    /// 路径不合规定，或者不是能读写的那几种文件（project.md 第 3 节）。
    bad_path(path: String)
    /// 没有这个文件。
    missing(path: String)
    /// 文件在读过以后又变了，或者要新建的文件已经存在。重新读一次再改。
    stale(path: String)
    /// 文件不是 UTF-8 文本。
    not_text(path: String)
    /// 文件太大。
    too_large(path: String)
    /// `x.pack` 里的本地依赖指到了项目目录外面。
    denied(path: String)
    /// 超过了宿主规定的时间。
    timeout
    /// 别的原因，例如磁盘满了、git 依赖还没有下载。
    failed(reason: String)
}

/// 一个 X 项目的源码，由宿主提供（project.md 第 2 节）。
/// 同一个项目一次只做一件事，后来的调用排队。
pub interface Project @1 {
    /// 列出能读写的文件，按路径排序。
    fn list() -> Result[List[Entry], ProjectErr]
    /// 读一个文件。
    /// path: 路径，相对于项目目录
    fn read(path: String) -> Result[Source, ProjectErr]
    /// 改几个文件：要么都改，要么都不改。撤不回来，调用时要写 `fire`。
    /// changes: 改动，每个文件最多一处
    fn write(changes: List[Change]) -> Result[Unit, ProjectErr] uses fire
    /// 检查，同 `x check`。返回的问题里没有错误，就是通过。
    fn check() -> Result[List[Problem], ProjectErr]
    /// 检查，再运行测试，同 `x test`。
    fn run_tests() -> Result[Tested, ProjectErr]
    /// 检查，再编译成镜像，同 `x build`。以前编译出来的镜像不受影响。
    fn build() -> Result[Built, ProjectErr]
}

/// 新建一个文件。
/// path: 路径
/// text: 全文
pub fn Change.create(path: String, text: String) -> Change {
    return Change { path: path, text: some(text), base: none }
}

/// 改一个读过的文件。
/// path: 路径
/// old: 读到的内容
/// text: 新的全文
pub fn Change.edit(path: String, old: Source, text: String) -> Change {
    return Change { path: path, text: some(text), base: some(old.rev) }
}

/// 删掉一个读过的文件。
/// path: 路径
/// old: 读到的内容
pub fn Change.remove(path: String, old: Source) -> Change {
    return Change { path: path, text: none, base: some(old.rev) }
}

/// 有没有错误（警告不算）。
/// problems: 编译器报告的问题
pub fn has_errors(problems: List[Problem]) -> Bool {
    return problems.any(|p| not p.warning)
}

/// 写成一段文字，和 `x check` 显示的一样，可以直接发给模型。
pub fn (p: Problem) text() -> String {
    const kind = level(p.warning)
    const head = "\{p.file}:\{p.line}:\{p.col}: \{kind} \{p.code}: \{p.message}"
    const hint = p.hint else {
        return head
    }
    return "\{head}\n  hint: \{hint}"
}

/// 测试全部通过。
pub fn (t: Tested) is_ok() -> Bool {
    return not has_errors(t.problems) and t.failures.is_empty()
}

/// 一根线的镜像。
/// name: 线的全名，例如 `shop.Cart`
pub fn (b: Built) image(name: String) -> Option[String] {
    for i in b.images {
        if i.name == name {
            return some(i.path)
        }
    }
    return none
}

fn level(warning: Bool) -> String {
    if warning {
        return "warning"
    }
    return "error"
}
