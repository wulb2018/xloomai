# 拾页

一个离线摘录簿。把一段文字和出处留到以后再读，也可以按内容和出处搜索，归档后随时恢复。Windows 版通过 X 桌面的应用页运行，可以用 F2 回到编辑器。Windows 和 Linux 均可直接运行 X 线。

## X 和页面的分工

[main.x](main.x) 的 ShelfBook 保存摘录和版本号，负责去重、过滤、分页和状态变更。最多 64 条，归档条目也计入总数。正文和出处分别限制为 2048 和 256 个 UTF-8 字节。相同内容可以登记不同出处。浏览按编号倒序，搜索忽略大小写。每次写入带上最近一次看见的 revision。版本有变化时保留草稿，先重新查看，避免重放。

[ui](ui/index.html) 使用相对路径加载脚本和样式，通过现有 x.call 调用三个工具。点「保存摘录」或按 Ctrl+Enter 保存。页面按纯文本显示内容，不加载远程资源。试运行和正式运行的数据分开，试运行的记录不会随应用导出。正式数据由宿主为 keep 单独保存。没有申请目录、程序、网络或凭据。不要把秘密放进摘录。

## 在本机运行 X 线

从仓库根运行。若没有命令行工具，先离线编译 x 和 xhost。用自己的空白目录验证，勿与已运行的桌面应用共用状态。

```text
target/debug/x build examples/clippings --locked --offline --out target/clippings
target/debug/xhost --control --state target/clippings-data target/clippings/clippings.ShelfBook.xs
```

Windows 程序名可加 .exe。收到 ready 后在终端逐行输入。首次浏览返回空列表和 revision 0，保存成功后再次浏览能看到条目。正常结束输入后用同一状态目录重开，先读取新的 revision 再写入。

```json
{"id":1,"op":"call","strand":"clippings.ShelfBook","tool":"browse","args":{"query":"","archived":false,"page":0}}
{"id":2,"op":"call","strand":"clippings.ShelfBook","tool":"collect","args":{"body":"编织未来","source":"书摘","expected":0}}
{"id":3,"op":"call","strand":"clippings.ShelfBook","tool":"browse","args":{"query":"未来","archived":false,"page":0}}
```

## 用 Windows IDE 交付

按[桌面项目约定](../../ide/x/README.md#项目和应用)建名为 clippings 的项目。源码清单为 x.pack、main.x 和 ui 下的 app.json、index.html、shelf.css、shelf.js。下列 PowerShell 在独立的临时配置中准备项目，保留用户已有数据。先按[桌面打包说明](../../ide/x/README.md#从仓库构建)生成工具，再用 `ide/desktop/pack.cmd target/debug ide/dist/X-Desktop` 生成开发包。此处只打开 IDE，加载和启动项目无需设置模型。

```powershell
$root = Join-Path $env:TEMP ("clippings-" + [guid]::NewGuid())
$apps = Join-Path $root "desk/apps"
New-Item -ItemType Directory -Path $apps -Force | Out-Null
$files = @{}
foreach ($name in @("x.pack","main.x","ui/app.json","ui/index.html","ui/shelf.css","ui/shelf.js")) {
    $files[$name] = [IO.File]::ReadAllText((Resolve-Path -LiteralPath "examples/clippings/$name").Path)
}
$json = @{files=$files} | ConvertTo-Json -Depth 4 -Compress
[IO.File]::WriteAllText((Join-Path $apps "clippings.json"), $json)
$old = $env:X_STUDIO_HOME
$oldGroup = $env:X_STUDIO_KEY_GROUP
try {
    $env:X_STUDIO_HOME = $root
    $env:X_STUDIO_KEY_GROUP = Split-Path -Leaf $root
    Start-Process -FilePath "ide/dist/X-Desktop/xstudio.exe"
} finally {
    $env:X_STUDIO_HOME = $old
    $env:X_STUDIO_KEY_GROUP = $oldGroup
}
```

输入 `/打开 clippings`，再输入 `/启动`。在 IDE 中要求智能体交付时，需按项目设置使用模型，可能发送项目内容和试用页面。先试运行、查看页面和实际操作，核对权限及源码后再确认交付。导出的单文件内含编辑器、源码和本机工具，目标系统需要 WebView2。请在不同的私有目录使用独立的试验配置，勿指向自己的正式项目。
