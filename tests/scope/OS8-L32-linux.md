# L32 软件表面与换代

基线 49bdb76。A 在两端离线构建后执行 `python -B tools/os8/surface.py`，
WSL 使用 python3。在临时目录构建真实 orbit.x 及换代和未许可着色器副本。
驱动只观察上传，不打开窗口或使用 GPU。

- 无适配器返回 false，显式软件计算的平方回读通过。最小化两步不提交。
  恢复后 801×501 在 150% 和 125% 分别取整为 1202×752 和 1002×627。
  每端提交 100 帧，序号连续，最大单帧顶点和纹理合计 2456 字节。
- 计时从驱动 next 到 fence 回调，含 X 侧场景计算和上传，调试构建与全量回归并行。
  p50、p95、p99、最大值单位为微秒，Windows 378、574、707、744，
  WSL 419、623、734、779。这些数值不能代表实际呈现帧时或显存占用。
- 未授权资产 17 在 present 前拒绝，驱动没有收到帧。设备丢失后不再提交。
  首帧栅栏未完成时退出调用，后台排空模拟延迟 200 ms，在排空中请求更新到 @2。
  确认实例变更和撤权后旧驱动仅排空一次。未覆盖真实驱动、原生着色器和显存。

## 3b94185 原生宿主离屏补测

按 runtime/core/GRAPHICS.md 构建独立 GPU 工作区，增加 --offline。运行 squares
和 orbit 的 3 帧离屏命令，再把 3 改为 300。Windows D3D12 使用 Intel UHD 770。
WSL 默认两条均拒绝 unsupported，追加 --allow-software 后使用 llvmpipe LLVM 21.1.8。
两端计算结果均为 true，3 帧及 300 帧各自末帧读回 2304000 字节，非背景像素
均为 93926。只比较计数，不能证明颜色完全一致。

双端回归同时运行，开发构建单次 300 帧进程耗时 Windows 6.195 s、WSL 5.739 s，
折合每帧 20.65、19.13 ms，含初始化、步进、排空和读回。不可用来比较 GPU 性能。
Windows 另起一次 300 帧，按子进程 PID 筛选 GPU Process Memory 的 Shared Usage
和 Dedicated Usage，各适配器取 5 次样本。活跃适配器共享用量最高 477892608 字节，
专用最高 0。采样会漏峰，覆盖整个进程与驱动，不能直接和单表面预算比较。
仍缺 Linux 硬件显存、真实窗口逐帧延迟和原生驱动失效恢复。

## [A] 0594820 原生窗口分段计时

按 [GRAPHICS.md](../../runtime/core/GRAPHICS.md) 准备锁定依赖与
`target/r32out/orbit.Orbit.xs`。在空闲桌面串行运行，不要主动关闭窗口。
Windows 使用 `python -B tools/os8/window.py`。WSL 用以下命令，硬件机先去掉
`--allow-software`。Xvfb 缺 libxkbcommon-x11 时把 libxkbcommon-x11-0 与
libxcb-xkb1 解包到 target/L32-xkb/deps，仅为该次命令指定库路径。

```sh
env -u DISPLAY python3 -B tools/os8/window.py --allow-software
xvfb-run -a env -u WAYLAND_DISPLAY LD_LIBRARY_PATH="$PWD/target/L32-xkb/deps/usr/lib/x86_64-linux-gnu" python3 -B tools/os8/window.py --allow-software
```

工具只在临时副本为窗口路径增加单调时钟。核对帧号连续、时间有序、X 返回值及
320 次提交。保留每帧取图前、取图后、提交后和 present 返回后四个纳秒时间戳。
去掉 20 帧预热，按最近秩统计 300 帧。相邻返回间隔包含帧间工作、栅栏及计时输出。
下表为 2026-12-26 调试构建，各列依次是 p50、p95、p99、最大值，单位毫秒。

| 环境 | 取图至 present 返回 | 相邻返回间隔 |
|---|---|---|
| Windows UHD 770 D3D12 | 0.940 / 1.111 / 1.294 / 1.471 | 26.238 / 33.624 / 34.514 / 39.000 |
| Xvfb llvmpipe | 1.580 / 2.466 / 2.833 / 3.043 | 18.718 / 20.068 / 20.604 / 20.897 |
| WSLg Wayland llvmpipe 1 | 1.458 / 1.913 / 2.312 / 2.846 | 18.484 / 19.013 / 19.574 / 20.290 |
| WSLg Wayland llvmpipe 2 | 1.430 / 1.805 / 1.947 / 2.360 | 18.426 / 18.829 / 19.025 / 19.308 |
| WSLg Wayland llvmpipe 3 | 1.472 / 1.916 / 2.296 / 2.326 | 18.542 / 19.144 / 19.451 / 19.731 |

早期只计总耗时的 Wayland 首轮第 27 帧耗时 264.461 ms，间隔 281.477 ms。
三次分段复跑未复现，原因未定。不要用分组分位数推断画面显示时间或跨机性能。
未在 Linux 硬件上测试，真实驱动丢失与恢复仍待独立环境。
