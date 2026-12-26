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
- Trails 要求 gpu 提供 std.graphics.Graphics@1、sounds 提供 pulse.stage.Sounds@1。一个场景只织入一个声音输出端。device 为 none 时不发声。[Recorder](recorder/main.x)只保留最后一段 PCM，可用 samples 导出。它不读取麦克风。[Playback](playback/main.x)要求单独放行 std.voice.Audio@1 播放，按实际接受帧数前进，最多八次。零进展不忙等。仅请求输出。运行时 2d2efb4 单键加载仍误要求其他语音接口的类型，故该设备路径尚不能独立运行。不要扩大调用方权限。
- Report.inputs 记录所有进入模拟的输入，frame_us 只记录完成呈现的帧，包括等待时间。presented 不含仅受理但未完成的帧。short_audio 记录未交付整段音频的次数。帧时间受窗口轮询、负载、驱动和设备影响，不等于纯模拟耗时。

## 已验证的范围

Windows 与 WSL 各用 1、2、8、32 个运动体重放 120 条输入，分割点 1、37、84、119 的续播与整段相同。模拟图形提供方和离线 Recorder 同时运行，逐次把报告送给另一个独立程序比对。模拟设备的等待时间不能用来宣称硬件帧率。真实显示、播放、内存和调度验收仍需平台后端。
