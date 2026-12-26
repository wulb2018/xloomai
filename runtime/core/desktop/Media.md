# std.media 的嵌入端

[第 29 节](../../../spec/std.md)定义数据合同。[X 预览示例](../../../spec/examples/viewer.x)只需要 Media。两项放行都按线名和依赖键安装，disallow 后重新放行要等实例重新激活。

## 内容处理

Runtime::allow_media 接收 Media。宿主提供受信解释器、独立依赖目录和字体表，全部使用绝对路径。不得允许调用方替换解释器、模块、字体或父目录。字体表把公开 family 映射到已批准的本地字体文件，最多 64 份，每份最多 64 MiB。缺少字形或未登记字体时返回 unsupported。当前按单个字体、语言和基础方向塑形，按簇折行，无自动字体回退或完整的混合方向分段。

双端验证使用 CPython 3.13 Windows、3.14 Linux，独立目录中的 Pillow 13.0.0、pypdfium2 5.16.0、uharfbuzz 0.57.0、freetype-py 2.5.1。库和字体不随源码分发。运行时不安装依赖、不搜索 PATH、不调用 shell。每次请求启动一个使用 -ISB 的进程，清空继承环境，Windows 保留 SystemRoot。通过匿名管道传输，不落盘。PDFium 只接受内存数据，按每点一像素渲染指定静态页，不初始化交互表单、脚本或附件处理器。进程的内存和寿命限制不提供完整的操作系统权限隔离。分发时宿主仍须按本地策略隔离原生解码库并核对版本、许可和来源。

- MediaBudget 的 bytes、pixels、pages 与每次请求分别取较小值。进程内同时最多两个处理或输出请求。每个解码进程 Windows Job 提交内存或 Linux RLIMIT_AS 限 512 MiB，timeout 由宿主设置，最高 120 秒。取消、撤权、超时会终止并回收子进程。
- 仅接收单帧 PNG、JPEG。返回紧密排列的 RGBA8。编码忽略输入行尾填充，JPEG 要求全不透明。PDF 页号从 1 起。区分 budget_exceeded、password_required、corrupt_media、unsupported 和 timed_out。
- 排版最多 100000 个标量及 100000 个字形，字号不超过 512 像素。每份授权保存最近两次排版的布局，render 必须逐字节匹配。发生替换或撤权后应重新排版。字体标识不含文件路径。

## 截图与打印

Runtime::allow_media_output 接收 MediaOutput。own、desktop、print 分别启用。MediaPortal 是可信 UI 宿主的适配接口。没有已授权的系统门户或自有窗口渲染器时不放行。示例预览没有桌面权限。

1. 每个实例单独建立适配器。capture 由宿主核验当前窗口所有权或系统选择器签发的显示器许可，逐项比对请求、代和操作号。自有窗口取其自身缓冲，不截桌面再裁切。拒绝时不得改用另一来源。不得复制受保护内容。
2. 返回 Captured 时附实际 Consent 和紧密 RGBA8。保护状态、窗口、屏幕或许可发生改变时，立即将本次 valid 原子标志置为 false 且永不复用。运行时拒绝 protected、来源不符和无效代，在交付时再检查标志。
3. 截图按代和操作号去重。打印按操作号去重。两者合计每份授权最多 65536 项，失败也不重放。提交前剔除栅格填充。print 必须在宿主持久队列用应用身份和操作号去重，跨进程恢复先查询该队列。回调报错保守报告 submission_unknown 和 outcome_known=false。取消不能撤回已经提交的物理打印。
4. 两个回调均须检查停止信号并有界返回。平台 UI、受保护内容标志和持久打印队列由嵌入端提供，本模块不会自动打开系统截图对话框或连接打印机。
