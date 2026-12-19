# C1 后端

`x_codegen` 接受通过校验的 XIR v0.1 单元，用 Cranelift 0.132.3 生成 Windows x64 机器码。`x_link` 构造 ABI 描述符，调用 rust-lld 并检查 PE 镜像。当前选用 SSE4.1 来实现浮点取整，栈探测和内存操作都在镜像内完成，不依赖 CRT。

## 从 XIR 到运行

以下命令在仓库根目录运行。只织入可信输入生成的镜像。XIR 校验器检查类型和控制流，无法证明原生指针的有效性。

```powershell
cargo run -p x_codegen --bin xir-build -- compiler/codegen/examples/hello.xir target/c1/hello.xs
cargo run -p x_runtime --bin xrt-inspect -- target/c1/hello.xs
cargo run -p xhost -- target/c1/hello.xs
```

`hello.xir` 声明了一个可选接口。第一次激活在帧首写入恢复点并让出。第二次激活从帧中读出恢复点，向宿主记录 `Hello from XIR!`，然后完成。可以观察到一次 Iter、一次 Log、Activated，最后 Removed 的 unmapped 为真。

以下第一条命令需要支持 `unit ... library` 的新版 `x_xir`。原始 v0.1 草案可直接运行第二条。

```powershell
cargo run -p x_codegen --bin xir-build -- compiler/codegen/examples/duration.xir target/c1/duration.obj
cargo run -p x_codegen --bin xir-build -- spec/xir-examples/fanout.xir target/c1/fanout.obj
```

## 输出与接入

- 前端可直接传 `&x_xir::Unit` 给 `x_codegen::object(unit)` 或 `x_codegen::build(unit, path)`。两者都会调用 `x_xir::verify`。文本入口为 `x_codegen::read_unit(text)`。独立的 `xir-build` 供后端开发使用，正式 `x build` 在 E1 接入。
- `.obj` 包含代码和常量，可用于库单元和线单元。定义的函数名以 `x_fn.` 开头。原生函数与宿主适配函数分别保留为 `x_native.*`、`x_host_v5.*` 外部引用。生成目标文件不包含线描述符，不能直接织入。三个规范示例在这一阶段验证到目标文件。
- `.xs` 重新按 ABI v4 编译，包含线头部、依赖接口的规范字段与指纹链、激活帧布局、入口和基址重定位。支持版本为 1 的无状态织入体、普通函数、常量、栈槽、内存操作、分支、循环、接口依赖、`host.log` 和 `fail`。断线时先记录原因再触发宿主故障隔离。取消、工具、提供接口、占用、膜、during、其他宿主操作和外部原生函数尚未接入。遇到这些需求时返回错误，保留既有镜像。
- `x_link` 默认查询 rustc 的 sysroot 和宿主平台。需要指定工具链时可把 `X_RUST_LLD` 设为 rust-lld 的绝对路径。链接过程在输出目录下的独立临时目录中进行，完成 PE 检查后才替换目标文件。运行时仍会执行自己的装载与描述符校验。

## 调用约定

按 [XIR 第 8 节](../../spec/xir.md) 的约定，每次调用都先传当前宿主上下文。单个返回值走 Win64 返回寄存器。多返回值由调用方再传一个结果区地址，每个结果占 8 字节，按机器类型读写低位。直接调用、间接调用和原生适配器遵循相同约定。宿主适配器先接收上下文，接着是必要的端口和成员序号（i32，按各自声明顺序从 0 计），最后是 XIR 指令上的值参数。
