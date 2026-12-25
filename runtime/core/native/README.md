# R08　嵌入宿主的静态 C 适配器

适用于可信、线程安全、同步返回的 C 库。宿主决定链接什么、放行给哪根线的哪个键。普通 xhost 不增加装载参数。X 不能指定库路径或符号地址。原生代码与宿主同进程并拥有它的系统权限，不能用它隔离不可信代码。动态库、异步回调、线程亲和对象和可转交指针均不在本入口的支持范围内。

## 跑通一个调用

从正式工作树根运行，先 cargo build --workspace。Windows 使用 VS x64 开发者终端和 Python 3.10+。Linux 使用 x86_64 GNU、cc、ar、Python 3.10+，将 python 换成 python3。

```text
python -B runtime/core/native/demo.py
```

[示例](demo.py) 在 target 下新建目录，合并 [functions.json](../../../spec/abi-examples/functions.json) 和 [sum.json](../../../spec/abi-examples/sum.json)。[C 侧](example/sample.c) 包装 126 的 abi_visit，回调和上下文留在 C 内。[调用方](example/caller.x.in) 使用生成的接口，[嵌入宿主](example/main.rs) 注册并在结束时收回。双端实测结构体 id 12、delta -17 保持，tag 254、code 23130、flags 165、scale -1.25。三个字节求和得到 6，空输入得到 0，首字节为 255 时交付 err(-2)。收回后 native 所有计数归零。

## 接自己的库

```text
python -B runtime/core/native/generate.py spec/abi-examples/functions.json --x target/debug/x.exe --target x86_64-pc-windows-msvc --module sample --header reference.h --out target/generated
```

Linux 改用 target/debug/x 和 x86_64-unknown-linux-gnu。输出目录须尚不存在。生成器固定输入后调用同一个 [x abi](../../../spec/c-abi.md) 的三种输出，再以 x lower 取得实际 XIR。

- sample.x 提供值类型和 NativeApi@1。放在名为 sample 的模块中。应用可在同模块追加线，或使用模块导入，接口全名必须一致。
- adapter.xir 供核对。相同内容已嵌入 adapter.rs。分别用对应目标编译 Rust 和 C，链接生成物必须成对，适配器入口名包含声明、布局、头文件名和 XIR 的摘要。摘要只检查配对，不认证库来源或文件内容。
- adapter.c 需要原始头和库。用与目标库相同的头、宏、对齐和默认调用约定编译，C11 断言检查原型、字段和布局。用 C 编译器处理按值参数与返回寄存器。Rust 与 C 之间只传一次调用的受限字节片，记录按字段、固定数组按元素转换，忽略 C 填充。每个入口的输入与输出按值数据合计上限 64 KiB。字节片走现有本地编解码配额。
- 嵌入者核实库确实不保留借用地址、成功时完整初始化输出，才可调用生成的 unsafe adapter()。用 Runtime::allow_native 指定线全名、键及替换等待上限。接口名、主版本、成员顺序、类型和效应须匹配。相同名字的镜像更换后重新核验记录。虚拟时钟拒绝注册。
- bytes 长度为零时仍提供有效地址。bytes_or_null 只在空时传 NULL。out 状态非零时仅复制错误码，不读输出。void 不返回数据。生成器拒绝 callback 和 context。新增普通函数只改声明、库与调用方，重新生成并链接。
- 每代放行共享本地并发上限。已进入 C 的调用不能强制打断。取消或封口后不再交付迟到结果，已经发生的外部效果不会自动回滚。适配器必须在有限时间返回。用 resource_snapshot().native 观察，用 revoke_local 和 LocalDrain::wait 确认实际退出。未获确认时不得提前卸载代码或释放其依赖。

[测试员 A 范围](../../../tests/scope/OS2-R08-codex.md)
