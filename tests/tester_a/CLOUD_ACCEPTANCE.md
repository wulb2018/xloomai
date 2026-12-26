# 独立 Linux 云机验收记录 · 测试员 A

- **日期**：2026-12-26
- **固定提交**：`b796eb0`（`test` 工作树同步 `master`）
- **范围单**：`tests/scope/OS-Linux-cloud-linux.md`、`tests/scope/OS4-L18-pair-linux.md`、`tests/scope/OS7-L28-launcher-linux.md`、`tests/scope/OS-Linux-A-linux.md`（LA01、LA02）
- **安全与脱敏声明**：所有复验均在云机自建 `0700` 临时目录内只读复制原包执行，未修改系统配置/服务/信任库，复验后已清理全部临时文件与转发进程；本文不含主机地址、账户、密钥、证书或 SSH 调试输出。

## 1. 环境对照（Item 1 / L04）

- **独立无桌面云机**：`x86_64` Ubuntu `26.04`，内核 `7.0.0`，`glibc 2.43`，4 逻辑核，Python `3.14.4`；`gcc`/`cc` 存在，`rustc`/`cargo`/`pkg-config` 均缺失；`DISPLAY` 与 `WAYLAND_DISPLAY` 缺失，`DBUS_SESSION_BUS_ADDRESS` 可达；`probe.py` 报告 `wsl=false`、`container_marker=false`、`environment=native_candidate`、`session=headless`。
- **结论**：无 Rust / 无桌面主机可直接运行既有 Linux 预构建包（L18、L28、L21），所有检查均通过，无缺失运行时依赖或产品错误。

## 2. 双向 TLS 与本地 UDP（Item 2 / L18）

- **产物摘要核对**：`L18-7d1b82a/manifest.json` SHA256 = `612af9b8f384ef1a76033ee14c9cc87ad2ddcf9b4fb5127d2dc7a2153a807073`；清单内 5 个文件（`client`、`network.Probe.tools.json`、`network.Probe.xs`、`pair.py`、`probe.py`）逐文件 SHA256 全部一致。
- **双端本地 `--local`**：
  - Windows 本地构建包：`wrong name delivered no byte, correct name delivered marker` / `TLS client passed, UDP local only`（通过，UDP 仅本机执行）。
  - 云机 Linux 副本：`wrong name delivered no byte, correct name delivered marker` / `TLS client passed, UDP local only`（通过，UDP 仅本机执行）。
- **跨机双向 TLS（经 SSH 127.0.0.1 转发，`ExitOnForwardFailure=yes`，每轮新进程 + 新临时证书）**：
  - **方向 A（云机 Linux 服务端 → Windows 客户端，`-L`，3 轮）**：
    - 第 1 轮：2,891 ms，`srv_rc=0`，`cli_rc=0`（错名零应用字节，正确名交付 `!`）
    - 第 2 轮：2,370 ms，`srv_rc=0`，`cli_rc=0`
    - 第 3 轮：2,464 ms，`srv_rc=0`，`cli_rc=0`
  - **方向 B（Windows 服务端 → 云机 Linux 客户端，`-R`，3 轮）**：
    - 第 1 轮：2,247 ms，`srv_rc=0`，`cli_rc=0`
    - 第 2 轮：2,187 ms，`srv_rc=0`，`cli_rc=0`
    - 第 3 轮：2,247 ms，`srv_rc=0`，`cli_rc=0`

## 3. 隧道断开与恢复（Item 3）

- **建连前断开隧道**：先终止 `-L` 转发进程并确认本机监听端口关闭，随后启动 Windows 客户端。客户端在 TCP 连接阶段报错退出（`net.tcp.open`，`kind=other("io")`，`cli_rc=1`，耗时 4,572 ms），**未**误报为证书错误。
- **单轮结束后断开并重建**：确认旧转发端口无残留监听后，新建隧道与服务端/客户端进程完成第 4 轮双向握手（2,382 ms，`srv_rc=0`，`cli_rc=0`）。

## 4. 无 Rust 主机双槽启动器（Item 4 / L28）

- **产物摘要核对**：`L28-a34bfae/L28-linux.pyz` SHA256 = `0cc370ff8de2f01eae3aa0cea1e817613e0f931b62716a601db8ed7355405fc3`（一致）。
- **复验命令**（在自有 `0700` 空临时目录）：`python3 -I -S -B L28-linux.pyz --run`
- **结果**：退出码 `0`，输出 `committed rollback and interrupted activation recovered, both uninstalled`；退出后临时目录仅保留原包 `L28-linux.pyz`（已清理）。

## 5. 无桌面工作目录助手与千轮换代（Item 5 / L21）

- **产物摘要核对**：`L21-6d91ba6/SHA256SUMS` SHA256 = `f07eb2c0e465085385aa23753ec7b89ed0d991c84cdcf77f6d8bc1acd917bbdc`，清单内 7 个文件 `sha256sum -c` 全部 `OK`。
- **执行条件**：显式 `unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS`，按范围单布局在自有 `0700` 临时目录内执行（原生 Linux 使用 `group`）。
- **结果**：
  - `foreground`：正常完成，`exited(code=7)`，`out_cut=false`，`err_cut=false`。
  - `create` + 连续 8 次 `recover`：全部 9 次返回 JSON 完全一致，`work/counter` 仅包含单字节 `x`（无重复启动）。
  - `lost` 与 `finish`：返回终态完全一致。
  - `measure`（1,000 轮顺序换代）：总用时 `26.68 s`，`11,003` 条事件，CPU `27.16 s`，峰值内存 `22,867,968` 字节；轮时 p50 / p95 / p99 / 最大 = `26,632` / `27,310` / `27,599` / `30,584` μs；撤权排空返回 `reason="revoked"`、`signaled(9)`。

## 6. L28 分阶段强退与断网隔离（`b95ec6a` 补验）

- **产物摘要核对**：`L28-exit-b796eb0/L28-exit-linux.pyz` SHA256 = `932d6b31099ec800570201614d189acc531eac05e60b69111e39b34f46f1c2fb`（一致）。
- **复验条件**：在自有 `0700` 临时目录内经 `unshare --net` 断网命名空间运行（网络接口仅列 `lo:`），执行 `python3 -I -S -B L28-exit-linux.pyz --run`。
- **结果**：退出码 `0`，输出 `rollback, interrupted activation and 11 forced exits recovered, all uninstalled`；退出后目录仅余原包 `L28-exit-linux.pyz`（已清理）。

## 7. L21 双机控制连接中断与两代并存（`b95ec6a` 补验）

- **复验条件**：复用已校验的 `L21-6d91ba6` 包，在云机两个独立 `0700` 目录分别放置原版与 `next` 镜像（核对两 `.xs` 摘要不同），由本地 Windows 发起专用 SSH 连接。
- **结果**：
  - 并行 `create` 后各自新会话 `recover`，与首次输出逐字节一致。
  - 两个 SSH 进程分别执行 `lost > withheld` 且不回传客户端，确认两份 `withheld` 生成后主动终止两条 SSH 连接。
  - 按相反顺序（先 `next` 后 `orig`）重连调用 `finish`，两份输出均为 `104` 字节且与各自 `withheld` 逐字节相等，两个目录的 `work/counter` 均仅为单字节 `x`。

## 8. L39 无 Rust 独立 Linux 断网五次（十组）连续复跑（`b95ec6a` 补验）

- **产物摘要核对**：`L39-b796eb0/L39-host-linux.pyz` SHA256 = `b6dc80e43f231de52f9627e0a18acbc6af808105a911b23dda51d03ce8f64530`（一致）。
- **复验条件**：在自有 `0700` 临时目录内通过 `timeout 120 unshare --net python3 -I -S -B L39-host-linux.pyz` 串行运行 5 次（每次含首次与进程重启 2 组，共 10 组、10,000 轮、100,000 个终态）。
- **结果**：10 组全部 `baseline_after_each=true`、`final_zero=true`，丢失与重复均为 `0`；每秒终态 `1,662–1,787`，分组轮时 p99 `6.254–6.601 ms`，峰值常驻内存 `20,033,536–20,570,112` 字节。

## 9. 本地 WSL 隔离补验（`b95ec6a`）

- `tools/os4/local.py --identities`：通过（`identities=2`、`foreign_rejected=true`、`partial="unexpected_eof"`）。
- `tools/os8/observe.py --isolated`：通过（`DynamicUser` 服务 `200` 毫核、容器 `150` 毫核，均 `33554432` 字节 / `16` 任务 / `74` 字节单次报告）。
- `tools/os6/vault.py`：通过（`bindings=4 reopens=4 locked=denied restored=3 truncated=uncertain`）。
- `tools/os4/session.py`：通过（`drained_each=524288`、`retained_each=64`、`early=23`、`tree=deadline/signal 9`、`terminal=PTY`）。

## 10. L30 独立 Ubuntu 双身份服务复验（`d45513a` 终验）

- **产物摘要核对**：`L30-1018492/L30.zip` SHA256 = `292059bbf2ded96f90b546e339a1bf48fbe05ce9660afa0928863bb857e7b0f2`（一致）。
- **复验条件**：解包至自有临时目录并只读绑定至临时单元 `/opt/l30`（`PrivateNetwork=yes`、`PrivateTmp=yes`、`NoNewPrivileges=yes`、`MemoryMax=192M`、`TasksMax=96`、`RuntimeMaxSec=40`），未创建持久账户，未操作物理串口或系统服务配置，退出后已清理临时解包目录。
- **结果**：
  - `DynamicUser=yes`（实测 UID `65065`，`CPUQuota=20%`）：`limits="Finite(33554432)/Finite(200)/Finite(16)"`，`admin={commits:1, events:1, report_bytes:74}`，`ports={denied:"permission_denied", missing:"not_found", released:3}`。
  - `User=nobody`（UID `65534`，`CPUQuota=15%`）：`limits="Finite(33554432)/Finite(150)/Finite(16)"`，`admin={commits:1, events:1, report_bytes:74}`，`ports={denied:"permission_denied", missing:"not_found", released:3}`。
- **说明**：两次均以低权限临时服务单元执行（不将普通服务当作容器，容器隔离证据见第 9 节 WSL 复验）。

## 未测项（按范围单单列）

- 公网直连、跨机 UDP、物理断电/掉电、同一日志多写者、原生 Linux 严格进程树（`strict_tree`）、真实桌面/硬件/跨用户真实密钥库等场景均不在本轮云机条件内，单列未测。
