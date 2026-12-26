# 无窗口计算

Runtime::allow_compute 按线和键单独放行 std.graphics.Compute@1。授权与首次使用的实例绑定。Compute::new(None) 表示没有适配器，probe 返回 none。Compute::software() 是显式的软件计算，支持内置 square。不会自动选择软件或申请窗口权限。

ComputeDriver 由受信宿主提供，须报告真实后端与预算。扩展编号默认拒绝。实现 allows 前须校验部署来源、签名、布局和资源限制。不得从 X 接收本地路径或着色器代码。一次授权至多执行一次在途调度，冲突返回 busy。调用前核对输入长度、32 位范围、平方溢出和上传字节。回读必须与上传等长。

零时限不提交。驱动须观察时限和停止信号，自行排空或隔离旧任务。驱动错误、回读长度不符或在途超时令队列失效，不会重放。阻塞回调继续持有排空登记，实际返回后才可完成撤权。重新放行须建立新队列。

## 绘图表面

Runtime::allow_graphics 单独授权。Graphics::new 接收受信 SurfaceFactory 和同时存活的表面上限。每次成功打开返回独立 Surface，绑定到发起调用和授权代。宿主按物理像素预算检查初始尺寸、调整尺寸和恢复事件。工厂须为每个表面独立创建驱动状态，禁止将事件或栅栏移交给新表面。

提交前验证顶点、图层、三角形引用、纹理跨度和上传总量。顶点在宿主打包成五个小端 F32 和四个 RGBA 字节。扩展着色器编号默认拒绝，允许前由驱动核实部署来源、签名和布局。驱动负责核对渲染目标、深度与临时缓冲的实际显存开销。

一个表面最多保留两帧，序号从 1 连续增长。fence 返回 true 才释放对应帧及之前各帧，超时返回 false 保留资源。最小化时拒绝提交，恢复后须按新尺寸提交。驱动异常、关闭和设备丢失使旧表面失效。退出调用后由后台线程执行 drain，保留上传数据、并发名额及授权登记，直至驱动完成排空或已安全隔离。驱动不得在 drain 返回后继续引用上传数据。

## 可选原生宿主

在仓库根目录执行以下命令。独立 Cargo 工作区锁定 wgpu 和 winit，不改变默认宿主的依赖或授权。首次构建需要取得这些依赖。仅加载受信示例镜像。

```sh
cargo build --locked --manifest-path runtime/core/native/gpu/Cargo.toml --target-dir target/gpu32
target/debug/x build spec/examples/orbit.x --offline --out target/r32out
target/gpu32/debug/squares target/r32out/orbit.Squares.xs
target/gpu32/debug/orbit target/r32out/orbit.Orbit.xs 3 --offscreen
target/gpu32/debug/orbit target/r32out/orbit.Orbit.xs 4
```

Windows 使用 D3D12，Linux 使用 Vulkan。默认拒绝 CPU 适配器，允许软件验证时在各示例命令末尾追加 `--allow-software`。窗口需要可用的桌面。主线程取得窗口句柄并传递事件，工作线程初始化设备、执行调用和绘制。离屏模式在排空时读回最后一帧，输出字节数和非背景像素数。

每表面最多 8388608 像素，每帧上传最多 64 MiB。提交前按三张颜色图和一张深度图、两个等额在途槽估算，合计上限 384 MiB。每槽计入顶点及暂存副本、纹理及按 256 字节对齐的暂存行。此值不包含驱动内部开销，也不代表实际可用显存。调整大小前等待旧帧完成。排空等候栅栏最多 3 秒，失败时销毁该设备。设备丢失后由调用方重新打开表面并上传新帧。
