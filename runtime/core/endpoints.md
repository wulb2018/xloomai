# 嵌入端网络授权（R18）

在 weave 前用 Runtime::allow_net 放行地址，再对每个依赖键分别调用
Runtime::allow_endpoint(strand, key, NetworkPort, Network, wait)。
离线运行时和已执行 revoke_net 的实例拒绝安装。旧 Handler 和 listen 不变。

- Network 从默认空表开始。names 由宿主提供固定解析结果，不调用环境 DNS。
  解析和出站逐个核对原名、数字地址、包声明、实例许可和 targets。
  sources 核对入站数字地址。两表端口 0 表示该 IP 的任意端口。
  bindings 的 0 仅允许显式申请临时端口，另须开启 ephemeral。
  多播成员按组、接口和索引批准，hops 为上限。
- Listener 的 tcp_key 指定同一条线的 Tcp 依赖键。票据在交付时生效，
  仅在同次调用和原授权下可消费一次。每次调用最多保留 64 张。
  票据提供明文流。要求 TLS 的 Tcp 键不能接收明文票据。
- Tcp 出站可强制 require_tls 和 require_proxy。proxies 为宿主批准的
  HTTP CONNECT 代理名和地址，只隧穿已核准的数字目标，不自动附加凭据。
  TLS 用原名验证证书，roots 仅补充平台信任根。TLS 流不支持半关闭。
  断线由调用方显式重新 open，再次核权，不重放写入。
- 仅 Server 接收 service。宿主提供已绑定的监听器、authority、允许的
  WebSocket origins 和可选 TLS 接收器。监听器将设为非阻塞，宿主保留的
  Arc 由宿主自行释放。每次 open 处理一次 HTTP/1.1 交换，头部上限
  32 KiB，正文和升级后消息上限 16 MiB。请求不接收 Transfer-Encoding。
  响应可选固定长度或分块。升级前验证握手，升级后只交付完整消息。
- 资源与文件共用实例资源表。读结果交付后才消费缓冲。revoke_net
  取消等待并阻止再授权，用 wait_net_revoked 等待工作线程和资源实际释放。
  已交给操作系统的发送不能撤销。
