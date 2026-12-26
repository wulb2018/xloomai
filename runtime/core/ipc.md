# 本机通道与受管视图（R19）

## 宿主绑定

LocalPort::pair() 在可信宿主内生成 connect、accept 两个单次端点。
Windows 创建独占首实例的本机命名管道，拒绝远程客户，核对两端都是
本进程创建并持有的句柄，返回进程令牌用户 SID。Linux 用 UnixStream::pair
并核对两端 SO_PEERCRED，返回有效 UID。incarnation 仅在此服务进程内有效。
本版限同一宿主管理的配对端点，不能按路径接入外部进程。open 领取已连接端点，
没有待接入的客户队列。重连需重新配对并换代。

分别对两条线的依赖键调用 Runtime::allow_links。要转交时，先在各自
LocalPort 上调用 with_views 指定本端 Views 键，双方均须在使用 destination
前打开链接。每条消息使用四字节小端长度，最大 4 MiB。每个链接一次借出，
接收结果交付后消费，空消息、未就绪与正常结束分开。部分发送失败后关闭连接。

## 存储与权限

宿主通过 Runtime::allow_views 安装 ViewPolicy。ViewObject::new 接收已打开
的普通文件，宿主应提供非追加、可定位句柄，并经同一对象串行协调大小变化与写入。
按位置访问时检查文件长度，避免直接解引用可能被截短的文件页。
ViewObject::mapped 接收宿主已取得的 x_membrane::Segment，用现有系统共享映射和同步。
X 无法通过名称打开文件或共享区。单个视图最多 4 MiB。私有视图在打开时复制，
共享视图读写原对象。restrict 只缩权。flush 只支持共享文件活视图，对整个文件
请求 sync_data，私有页、快照和无持久文件的共享内存不支持。

bound 放行直接打开，shared 放行共享，update 放行写。offer、receive 另行放行
收发，两端必须引用同一个 Arc<ViewObject>。只接收子区间时保持 bound 为 false。
每端最多八个未消费转交。普通消息不含票据。take_ticket 交付后登记在本次调用，
领取时核对链接、代、视图键、范围、共享方式与权限。原视图关闭或缩权使未领票据失效。
已领取快照独立，活视图逐次登记原授权，禁止再次转交活借用。
调用结束自动回收。用 revoke_local 和 LocalDrain 分开观察撤销与排空。

## 验证边界

Windows 和 WSL 的真实 X 调用覆盖同宿主双键、文件和共享区、独立快照、私有写、
单次领票与撤权。未验证跨用户外部服务、COM 或 D-Bus。
