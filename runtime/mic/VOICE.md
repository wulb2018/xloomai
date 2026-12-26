# std.voice 的宿主接入

参见 [语言合同](../../spec/std.md) 第 28 节。嵌入端按线名和依赖键分别调用 Runtime 的 allow_audio、allow_speech、allow_input。撤权用 disallow。不要把设备列表当成录音许可。

## 设备

在同一实例内给 Audio.catalog 和 Speech.devices 传同一个 Arc<pcm::Catalog>。用 replace 发布允许列出的 Port，指定默认项。设备增删、重新选择、休眠恢复时宿主必须及时重新发布，哪怕显示名称相同。旧 epoch 不能打开新流，旧流失效后重新列举和选择。录音和播放分别检查 record 与 play。

Windows 可用 pcm::WinMm::enumerate 枚举输入或输出，打开时复核枚举名称。设备序号和名称无法独立鉴别同名硬件，宿主仍须监听变化。Linux 可由宿主给 pcm::Alsa::new 传入已审核的固定 PCM 名，依赖 libasound.so.2。禁止从 X 参数构造设备名。虚拟设备实现 pcm::Device 和 pcm::Stream，操作应非阻塞，暂时无数据返回 None，移除返回 NotConnected。

单声道小端有符号 16 位，8000 至 192000 Hz，驱动仍可能拒绝格式。播放按实际接受的帧数推进。采集样本在交付确认后消耗。音量作用后的均方根至少为 512 时报告有声，这一标志不能区分人声与噪声。

## 识别

Speech 默认没有任何识别权限。Windows 的 local_system 使用 16 kHz 本地 SAPI，Linux 未提供系统引擎。offline 只调用宿主按名注册的 Recognizer，要求本地处理并定期检查停止信号。失败不切换引擎。

本机识别期间取消调用或收回授权，调用方可停止等待。运行时丢弃迟到结果，但工作线程仍占用旧授权的并发名额，直到引擎返回。收回后在管理线程用 LocalDrain.wait 确认实际退出，不能把 is_closed 当成退出证明。不要在等待返回 false 时卸载引擎。此机制不会强杀不合作的进程内引擎，要求硬退出期限时需由宿主另行隔离。

### 独立识别进程

需要在引擎阻塞时回收进程，可将受信任的固定程序注册为命名离线引擎。每次调用创建一个新进程。示例中的 `worker` 由宿主提供完整路径，文件和依赖目录不得由应用写入。

```rust
let engine = x_runtime::ProcessRecognizer::open(worker, std::time::Duration::from_secs(45))?;
let mut speech = x_runtime::Speech::default();
speech.offline.insert("dictate".into(), std::sync::Arc::new(engine));
```

选择 `offline("dictate")`。Windows 用 `cargo build -p x_mic --bin x-dictate` 构建本机 SAPI 工作者。Linux 上该程序返回失败，宿主可注册兼容的本地程序。原有 local_system 和直接调用 x_mic::transcribe 的入口仍在进程内，不会自动查找、启动或回退到其他程序。

- 不传参数。空临时工作目录，不继承宿主环境，Windows 只设置系统目录 SystemRoot 和 windir。标准输入是单声道 16 kHz、16 位小端 PCM WAV，以 EOF 结束。成功必须完整接收输入，退出码为零，标准输出是非空白 UTF-8 文字，至多 65536 字节。标准错误丢弃。
- 时限大于零且不超过一小时。超时或取消时终止 Windows Job 或 Linux 进程组，等主进程和管道工作线程退出。系统调用和清理有额外耗时。用 LocalDrain.wait 复核排空。
- 只支持受信任且不脱离进程组的离线引擎。进程管理不提供权限沙箱，独立部署时还应限制网络和文件访问。

remote 仅查找指定的 SpeechService::https。当前编译器仅为声明受管网络接口的线生成网络范围。远程调用方须在同一条线上声明例如 `need http: net.Http@1`，在 x.pack 限定 `allow net "主机:端口"`，宿主再用 allow_net 授予匹配范围。仅声明 Speech 时，即使包中写了范围也拒绝上传。纯离线使用无需网络依赖。

服务接收 HTTPS POST，正文为原始 PCM，最多 4 MiB，x-pcm-rate 为采样率。禁止跟随重定向。只接受成功状态、非空白 UTF-8 文本，最多 65536 字节。使用系统信任链。revoke_net 收紧出站权限，不能撤回已交付的字节。

## 输入

InputPolicy 独立控制粘贴、复制和允许注册的快捷键集合。InputHost 由可信桌面宿主实现，须在实际操作时验证窗口归属、前台焦点和绑定到该动作的一次性真实手势，并在 UI 线程执行系统调用。窗口号和递增序号本身不能证明手势。运行时另行拒绝重放。每个授权最多 64 项快捷键，Shortcut.active 应反映窗口存活，注销或释放对象时必须撤销系统注册。没有适配器就不授权。
