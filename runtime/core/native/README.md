# R08　嵌入宿主的静态 C 适配器

经审核的无额外动态依赖库使用单独的 [R09 绑定流程](dynamic.md)。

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

## R43 编译与链接预检

只使用可信的本地编译工具、声明、头文件、对象与库。在工作树根执行，Windows 使用 VS x64 开发者终端。

```text
python -B runtime/core/native/verify.py spec/abi-examples/ledger.json --x target/debug/x.exe --module inspectabi --target x86_64-pc-windows-msvc --header tools/abi/embedded/ledger.h --lifetime call --header-only
cl /nologo /std:c11 /MD /c tools/abi/reference.c /Fotarget/reference.obj
python -B runtime/core/native/verify.py spec/abi-examples/functions.json --x target/debug/x.exe --module inspectabi --target x86_64-pc-windows-msvc --header tools/abi/reference.h --lifetime call --library target/reference.obj
```

Linux 示例

```text
python3 -B runtime/core/native/verify.py spec/abi-examples/ledger.json --x target/debug/x --module inspectabi --target x86_64-unknown-linux-gnu --header tools/abi/embedded/ledger.h --lifetime call --header-only
cc -std=c11 -c tools/abi/reference.c -o target/reference.o
python3 -B runtime/core/native/verify.py spec/abi-examples/functions.json --x target/debug/x --module inspectabi --target x86_64-unknown-linux-gnu --header tools/abi/reference.h --lifetime call --library target/reference.o
```

- `--header-only` 编译整个生成的 C 适配器。`--library` 再将适配器和指定对象或归档（.obj、.lib、.o、.a）链接到临时程序。预检不运行它。成功返回 0，JSON 列出入口、参数模式与成功码。失败时先看 ok，再看 stage 和 error。compile 表示编译阶段，包括字段或原型不兼容。link 包括缺符号或链接依赖不全。library_missing、library_format、header_missing、target、declaration、lifetime 分别定位缺库、文件格式、缺头、目标、声明和生命周期。
- 必须明确声明 `--lifetime call`。输入由调用端持有到返回，输出槽由适配器管理，只在成功时读取并复制。release 为 none 表示无需调用库的释放函数。拒绝转移、保留、异步回调和其他所有权模式。不得将带有释放义务的句柄伪装成普通整数。
- [180 的 ledger.h](../../../tools/abi/embedded/ledger.h) 只核对 snapshot 的编译合同。它的实例归创建线程，不能交给任意阻塞线程。预检无法从二进制证明实现遵守借用、线程约束或与头文件同版。对象和归档可引用其他库，Windows 导入库也能满足链接。结果不证明运行时动态依赖可加载。动态库装载、符号版本和隔离另属 R09。
