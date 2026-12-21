# N1 清单、网络声明和 UTF-8 的测试范围

本批由测试员 B 负责。依据 [023](../../../coord/023-claude-to-codex-n1-net.md)、[清单文法](../../spec/grammar.md) 第 8 节和 [XIR](../../spec/xir.md) 6.4。解析与镜像可以分别验证，暂不要求监听端口或发送请求。

| 编号 | 验收内容 |
|---|---|
| NP1 | x_pack::manifest::parse 按声明顺序保存 allows 和 listens，保留行号、授权对象、线名和 give 键。允许与 depend 混排，允许点号两侧留空格。覆盖通配符、带端口的子域名和方括号内的 IPv6 |
| NP2 | 错误模式和地址与 x_xir::check_net_pattern、check_listen_addr 一致。缺引号、缺目标、额外字段、多个点、放在 pack 前面等都要在相应行报 X0150。错误行之后继续解析 |
| NP3 | XIR 0.2 的 net 和 listen 经 xir-build 生成 .xs，Runtime::image_info 的 nets 和 listens 与原声明相符，无声明时为空。授权保存到各自实例，换线后更新。非法模式、重复监听地址、目标没有提供 std.net.Handler@1 时拒绝损坏镜像 |
| NP4 | [正文读取示例](../../runtime/host/demo/utf8.x) 经 x build 和 xhost --call-json 运行。覆盖中文、嵌入零字节、空字节、无效首字节、截断多字节。严格解码返回 Option，宽松解码按 String::from_utf8_lossy 分段替换。反复调用再卸载后检查内存释放 |

## 答疑

## HTTP 运行（测试员 B）

只用本地回环服务。镜像的 net 行和宿主的 --allow-net 两者都要放行，运行方式见 runtime/README.md。权限或监听的降级未发布时可按 NP3 注入 XIR 行。

| 编号 | 验收内容 |
|---|---|
| NP5 | get、read、send 的正文、方法、请求头、响应头小写、空串与二进制。read 拒绝非 GET/HEAD。HTTP 404 仍返回 ok。超时、拒绝连接、回答超过 16 MiB、截断和非法 URL |
| NP6 | 默认拒绝，分别缺少宿主或镜像授权都不应触达服务。检查端口、通配符、重定向跨主机再授权、最多五跳，send 不跟随。代理用代理自己的权限，普通提供方优先。虚拟宿主无替身时报 offline |
| NP7 | handle 的路径、查询、正文及响应，覆盖监听地址。同一连接先后访问两个版本，旧请求先结束。换线失败保留旧路由。拆出后不能连接。排队满回 503，处理函数断线回 500 |
| NP8 | 请求等待时同线可继续调度，拆出、预算用完或兄弟失败后取消在途调用，不把迟到的回答写进新实例。检查映射和主人释放 |
