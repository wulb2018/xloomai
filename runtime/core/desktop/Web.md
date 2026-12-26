# std.web.Browser@1 本地应用

参见 spec/std.md 第 26 节。宿主通过 Runtime::allow_browser 固定可执行程序绝对路径、单个应用入口和部署时读入的 UTF-8 文件。只接受平铺文件名、一个 HTML 入口及配套 CSS、JS。最多 64 个文件，共 768 KiB，包含桥的初始化消息上限 1 MiB。X 没有目录、原始 URL、注入脚本或选择后打开任意路径的接口。

只部署可信且不可由调用者改写的程序和页面。此提供方只承载应用，预览、外站、设置与审批不能使用本桥。WebView2 每窗使用新的 InPrivate 配置，WebKitGTK 每窗使用独立临时上下文。只允许精确资源，禁止子框架、外站导航、下载、弹窗和网页权限请求。内容策略禁止脚本连接网络和创建 worker。该策略约束页面，系统引擎自身的更新或后台联网需由部署环境管理。

## 运行示例

在仓库根目录运行以下命令。

```sh
cargo build --workspace
target/debug/x build spec/examples/pages/pages.x --offline --out target/pages
cargo build -p x_agent --example pages
```

Windows x64 需要 WebView2 Runtime 和 .NET Framework。将 NuGet 的 Microsoft.Web.WebView2 1.0.3537.50 解包到 target/web23sdk/sdk。实测包的 SHA256 为 5EA526BBD728ADDA0DA4D31219267E96460494A427E4894C4E09D9F320F4B9AA。用 PowerShell 构建。

```powershell
$sdk='target\web23sdk\sdk'
$lib="$sdk\lib\net462"
$out='target\browser23'
New-Item -Force -ItemType Directory $out | Out-Null
Copy-Item "$sdk\runtimes\win-x64\native\WebView2Loader.dll","$lib\Microsoft.Web.WebView2.Core.dll","$lib\Microsoft.Web.WebView2.WinForms.dll" $out
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /platform:x64 /codepage:65001 /target:winexe /out:$out\web.exe /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.Web.Extensions.dll /r:$lib\Microsoft.Web.WebView2.Core.dll /r:$lib\Microsoft.Web.WebView2.WinForms.dll runtime\core\desktop\Web.cs
target/debug/examples/pages.exe target/pages/pages.Pages.xs target/browser23/web.exe spec/examples/pages --hidden-check
```

Linux 需要 Python 3、PyGObject、GTK 3、WebKit2 4.1、Soup 3 的 GI 类型库和 WebKitGTK 运行依赖。保留 web.py 的执行位和 LF。WebKit 沙箱保持启用。门户选择需要会话总线和 org.freedesktop.portal.FileChooser。

```sh
target/debug/examples/pages target/pages/pages.Pages.xs runtime/core/desktop/web.py spec/examples/pages --hidden-check
```

隐藏检查打开两窗，最多处理 120 轮后撤权，不允许选择文件。可交互环境下去掉 --hidden-check。只有宿主明确增加 --pick 且当前窗获得焦点并有用户动作时，才允许选取文件。GTK 使用异步门户，Windows 的对话框归发起窗口所有。结果只携带请求绑定的随机标识，提供方在交付、取消、刷新、关闭时释放暂存的只读文件。示例没有读取选中文件内容的操作。

## 验证边界

Windows 隐藏 WebView2 和 WSL 隔离 X11 WebKitGTK 2.52 两端均运行真实 pages.Pages。另用临时页面混入跨窗、额外字段、空白、超限、重复编号与无授权选择，两端分别交付五个有效答复，含左窗刷新、右窗连续应答及新一代中文回显。直接探测确认旧代答复被拒绝。无显示、缺引擎与隔离会话缺门户单独检查。WSL 通过项目临时目录解包依赖并只读挂载，没有安装系统包。尚未验证实际选择、交互拖放、Wayland WebKit、用户拒绝与真实系统取消时序。异常强杀时可能留下临时配置目录，不能以正常退出代替强杀验收。
