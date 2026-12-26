# 场景换线和模拟服务复核

2026-12-26 在 94ecb8b 复核 [Studio 和 Simulation](../../spec/engine/README.md)。仅使用本机受信镜像、私有临时副本、隐藏窗口和 IPv4 回环。沿用标准 Runtime、Tools、Desktop 和 [present](GRAPHICS.md) 接口，宿主没有引擎业务分支。

## 桌面与换线

1. 离线按锁构建 Studio，依据 [原生桌面](desktop/GUI.md) 构造隐藏 Desktop，仅对 studio.Studio 的 desktop 键授权。Windows 使用 WinForms，Ubuntu 使用 Xvfb、GTK 3 与临时只读类型库挂载。未配置 GTK 类型库时得到 gui.open 的 no_desktop。
2. 调用 edit 三帧，导出场景。将选中对象设为 0 后导入。再提交空配色，预期 false，重读仍与上次完整有效场景相同。把截断到 128 字节的镜像交给 Runtime::reweave，装载失败，旧场景仍可用。
3. 在临时源码副本把默认选中改为 1，重建后核对新旧镜像不同。宿主换入新镜像，原有 keep 场景仍选中 0。仅在确认新版可信后显式重新放行 desktop，重新绑定 Tools，再运行三帧。Windows 另验未重新放行时拒绝桌面。应用内 replace_logic 传入批准目录以外的相对路径，双端返回 denied。宿主直接换线与线内请求的授权不同。
4. 将 viewport(1) 的返回值作为完整 Frame 交给独立 X 图形客户端，打开同尺寸表面、提交、等待栅栏并关闭。双端各提交 5904 字节顶点，离屏回读 2304000 字节。Windows D3D12 和 WSL 软件 Vulkan 的输入来自各自计时的场景。原生控件仍为字符网格，未验控件内 GPU 合成。

## 无桌面和网络

取消显示环境变量后独立调用 Simulation.simulate，以场景中的世界和下一条输入取得参考结果。原版清单没有监听声明，强行 --listen 覆盖时宿主启动失败。只在临时副本按示例增加监听声明，未传 --serve 时无 listening 事件。显式映射至 127.0.0.1 的临时端口，向实际地址发送六次 HTTP 请求。

| 请求 | 两端结果 |
| --- | --- |
| 有效 POST /simulate | 200，完整结果与本地调用一致 |
| GET /simulate | 405 |
| 错误路径 | 404 |
| 非法正文 | 400 |
| 131073 字节 | 413 |
| 重复输入序号 | 422 |

退出控制通道后宿主正常结束。仅验证入站回环，未开放外部端口或增加出站权限。公网部署、真实显示器和物理设备另验。
