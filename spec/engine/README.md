# Pulse · 光轨与无头回放

这是用 X 写的固定步长二维引擎包。业务规则只在 [pulse](pulse/main.x) 内实现。图形、声音和窗口使用现有的通用接口。没有引擎专用宿主代码。

```text
x build spec/engine/replay --offline --locked --out target/pulse
x build spec/engine/trails --offline --locked --out target/pulse
x build spec/engine/recorder --offline --locked --out target/pulse
xhost --control target/pulse/replay.Replay.xs
```

等待 ready 后发送以下一行。保留控制输入，等收到回答再关闭。

```json
{"id":1,"op":"call","strand":"replay.Replay","tool":"simulate","args":{"balls":[{"x":480,"y":527,"dx":0,"dy":4}],"inputs":[{"sequence":1,"elapsed_us":16667,"direction":0,"paused":false}]}}
```

第一步撞上挡板，y 变成 525，dy 为 −4，contacts 和 tick 为 1。返回值可交给 resume，下一条输入从 2 开始。[回放程序](replay/main.x)不需要显示、音频或网络。与它独立构建的[光轨](trails/main.x)使用同一个包，在有提供方时调用 run。左右键控制挡板，球漏接后从上方回场。窗口最小化暂停，恢复不追补暂停期间的时间。

## 循环与资源

- 状态为 960 × 600 逻辑场地、1 至 32 个运动体、挡板、计数、动画与时钟。方向为 −1、0、1。按微秒积累 60 Hz 相位，每帧最多追赶八步，舍弃的整步计入 skipped。序号必须连续，最多一次交付 600 条。碰撞以整步终点的横坐标判定，侧墙镜像反弹，挡板检测向下穿越。它没有求解运动体之间的碰撞。
- 每步用 together 对同一只读快照分两批积分，按索引合并。返回前统一更新计分与 12 步闪光。相同输入可比较完整状态。该写法只声明可并行，不承诺运行时一定安排两个系统线程。
- [stage](pulse/stage/draw.x)验证配色、版本和音频资源，合成 40 ms 双频碰撞音。每帧把网格、记分条、拖尾和挡板打包成一次提交。确认栅栏后才提交下一帧。窗口失效、事件断号、预算不足、设备丢失、着色器出错及超时均结束并关闭。资源为调用内的值和受限句柄，不保存原生地址。
- Trails 要求 gpu 提供 std.graphics.Graphics@1、sounds 提供 pulse.stage.Sounds@1。一个场景只织入一个声音输出端。device 为 none 时不发声。[Recorder](recorder/main.x)只保留最后一段 PCM，可用 samples 导出。它不读取麦克风。[Playback](playback/main.x)要求单独放行 std.voice.Audio@1 播放，按实际接受帧数前进，最多八次。零进展不忙等。仅请求输出。运行时 dffa31d 已修复单键加载误要求无关语音类型的问题。Windows 与 WSL 均通过七种接口组合加载。正式 Playback 与 Trails 在模拟提供方上验证了 640 帧分段写入、零进展停止与关闭。真实设备需另验，不要扩大调用方权限。
- Report.inputs 记录所有进入模拟的输入，frame_us 只记录完成呈现的帧，包括等待时间。presented 不含仅受理但未完成的帧。short_audio 记录未交付整段音频的次数。帧时间受窗口轮询、负载、驱动和设备影响，不等于纯模拟耗时。

## 已验证的范围

Windows 与 WSL 各用 1、2、8、32 个运动体重放 120 条输入，分割点 1、37、84、119 的续播与整段相同。模拟图形提供方和离线 Recorder 同时运行，逐次把报告送给另一个独立程序比对。模拟设备的等待时间不能用来宣称硬件帧率。真实显示、播放、内存和调度验收仍需平台后端。

## 场景编辑与无头服务

```text
x build spec/engine/studio --offline --locked --out target/pulse
x build spec/engine/simulation --offline --locked --out target/pulse
xhost --control target/pulse/simulation.Simulation.xs
```

[Studio](studio/main.x) 用 std.gui.Native@1，它需要部署方提供桌面并显式放行。edit 打开有界会话。左侧编辑完整 JSON，右侧以原生逐行控件显示运动体、挡板与命中数，实心标记是 selected 指向的对象。足够宽的窗口才显示预览。输入有效时接纳整个场景，文本未完成或资源无效时保留之前的运动状态继续模拟。结束时保留最后有效版本，不持久化无效草稿。原生预览是字符网格。viewport 另行返回同一场景的 graphics.Frame 三角形命令供图形客户端显示，尚无原生控件内的 GPU 合成。

1. export_scene 导出版本 1、两种 RRGGBBAA 颜色、零起点选择编号和完整世界。可将文本另存为文件，再用 import_scene 恢复。输入最多 65536 字节，严格校验布局、运动状态、调色板和选择范围，拒绝未知字段。无文件授权时不自行落盘。
2. play 接收有序输入，整批成功才提交。窗口运行时用 hold 串行处理当前会话。keep 只保留可重新验证的场景 JSON。replace_logic 需要宿主放行替换目录，返回成功只表示已登记。替换后重新打开窗口。用 last_failure 检查回退原因。
3. [Simulation](simulation/main.x) 不需要 GUI、音频或模型。simulate 接收 session，其 world 为导出对象的 world 字段，inputs 为回放输入列表。返回同一版引擎的最终世界。每次请求独立。
4. 默认清单不监听。若在**临时副本**根包的 x.pack 添加 `listen "127.0.0.1:8703" to Simulation.web` 并重新构建，部署方可显式使用 `xhost --control --listen 127.0.0.1:8703=127.0.0.1:0 target/pulse/simulation.Simulation.xs --serve`。向 listening 事件中的实际回环地址 POST /simulate，正文是上述 session 对象。只允许 UTF-8，应用限制 131072 字节。路径错误返回 404，方法不支持返回 405，过大返回 413，编码或布局错误返回 400，模拟输入不合法返回 422。传输层仍需单独的请求体和并发限制。
