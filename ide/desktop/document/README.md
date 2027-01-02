# 本机文档提供方

`x-document.exe` 独立运行一次，使用 Windows 的 PDF 文字过滤器与页面渲染器。无需桌面程序、模型、网络或项目。参见 [X 阅读器](../../../spec/examples/read_pdf.x)和[请求与结果](../../../spec/std.md#291独立文档进程)。

独立调用仍用 `--pdf-decode`，错误文字跟随系统。IDE 的 PDF 镜像会在它后面加 `zh-CN` 或 `en`，让错误文字跟随界面。请求内容和路径检查相同。

从仓库根运行 `cargo build --locked --release --manifest-path ide/desktop/Cargo.toml -p x_document --bin x-document` 可单独生成程序。桌面打包会把它放在发行目录。桌面接入点 [io/guard.rs](../src/io/guard.rs) 处理审批凭据，[pdf.rs](../src/pdf.rs) 核对解码程序和镜像的安装路径。旧参数 `xstudio --pdf-decode` 会直接失败退出，避免误开新窗口。受信宿主把程序的绝对路径绑定到阅读器的 decoder 键。每次读取先核准文件，再向工具传入完整路径、首个页码和是否需要图片。不要让未受信的模型或网页直接调用这个示例。

单次调用只接受参数 `--pdf-decode`。从标准输入读一个 UTF-8 JSON 对象，字段为 path、first、last、picture，不接受其他字段。成功时输出 count、first 和 pages 或 images，图片以 Base64 表示。明确的解码失败用 error 返回。输入损坏或进程失败时不得使用残留输出。文字提取可能先处理整份 PDF。子进程与调用方使用同一系统账号，进程分离只用于故障和生命周期管理。

同一包内的 Rust 库供受信宿主使用。observe 只读属性，不在等待用户确认时占用文件。Evidence.pin 检查本机卷、普通目录和文件、父目录身份、文件身份、大小与时间。读请求保持禁止写入和替换的句柄。变更请求保持父目录句柄，允许移动文件，在发给工具前用 verify 重新检查。允许创建时可绑定空位。外部程序仍可能在最后检查后抢先改变文件，文件系统未报告的改动也可能无法识别。只应在可独占管理的目录中使用写操作。
