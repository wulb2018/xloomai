# 安全问题

发现安全问题，请发邮件到 **wulblxm@qq.com**，标题写“X 安全问题”。请不要先开公开的 Issue。

请写明：版本（`x --version`）、系统、怎样重现、会造成什么后果。不要附上真实的 key 或别人的数据。

目前只修最新的 beta 版。

## 哪些算安全问题

- 没有放行却能读写文件、联网、启动程序，或者读到 key；
- 收回许可以后仍能继续操作；
- 没有经过同意，`Preview` 的改动就被执行；
- 恶意的源码、包或网络数据，让编译器、宿主执行了不该执行的东西。

## 已知的边界

`.xs` 镜像是机器码，和宿主在同一个进程里运行。**运行来路不明的镜像，等于运行来路不明的程序**，权限检查拦不住恶意的机器码。只运行自己编译的，或者信得过的人给的镜像。

---

**English:** Please report vulnerabilities privately to wulblxm@qq.com, not in a public issue. `.xs` images are native code running inside the host process: only run images you trust.
