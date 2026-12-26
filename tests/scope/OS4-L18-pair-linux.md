# L18 双机准备

基线 49bdb76。A 可在各端离线构建工作区，运行以下命令。使用尚不存在的目录。
Windows 用 python，Linux 用 python3。服务端额外需要 Python cryptography。

```sh
python -B tools/os4/pair.py --prepare target/peer
python -B target/peer/pair.py --local
```

Windows 与 WSL 各自复核通过。每次在服务端生成一小时有效的临时证书，
仅授权本次客户端，私钥不随包传输。先错名握手，不得交付应用字节。
再按正确名称连接，服务端必须收到一个感叹号。mcp.test 固定指向本机，不访问真实服务。
UDP 截断、来源变化和空报文沿用本地检查，不能作为跨机数据。

获准后才传入隔离目录。按目标平台选择包，核对受信来源与传输摘要，保持 client 执行位。
清单只用于校验拷贝完整性。先执行 `python3 -B probe.py` 记录主机环境。
独立进程执行 `python3 -B pair.py --serve 0`，输出回环端口与单行公开证书。
通过已核准的 SSH 会话将客户端本机端口转向服务端回环端口。
只把输出的第二列传入 `python -B pair.py --client 本机端口` 的标准输入。再交换两端。
每次服务只接受两次连接，等待上限 90 秒。两端都应成功退出。

另用两个独立进程分别验证 Windows 自连、WSL 自连和 Windows 与 WSL 互为服务端。
四种组合均通过错名零应用字节和正确名称单字节检查。此处只经本机回环，
独立 Linux 结果见下。转发不覆盖公网直连、UDP 穿透或真实断网。

## 2026-12-26 独立双机

使用 7d1b82a 的 pair.py，Linux 包 manifest.json 摘要为
612af9b8f384ef1a76033ee14c9cc87ad2ddcf9b4fb5127d2dc7a2153a807073。
传输后逐文件核对。云端 Ubuntu 26.04.1 x86_64 无桌面，无 Rust，运行 WSL 构建的包。
先执行 --local，再由 Windows 用 SSH -L 转至 Linux 回环监听，最后以 SSH -R
从 Linux 转向 Windows 回环监听。仅绑定 127.0.0.1，开启 ExitOnForwardFailure。
两次均由服务端现场生成证书，客户端错名报 net.tcp.open 错误，正确名称 exchange 成功，
服务端分别确认错名无应用字节、正确名称收到 !。两次进程均正常退出。
