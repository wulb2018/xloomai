# C1 后端

`x_codegen` 接受通过校验的 XIR v0.1 和 v0.2 单元，用 Cranelift 0.132.3 生成 Windows x64 机器码。`x_link` 构造 ABI 描述符，把目标文件写成 PE 镜像并检查，不需要外面的链接器。当前选用 SSE4.1 来实现浮点取整，栈探测和内存操作都在镜像内完成，不依赖 CRT。

## 从 XIR 到运行

以下命令在仓库根目录运行。只织入可信输入生成的镜像。XIR 校验器检查类型和控制流，无法证明原生指针的有效性。

```powershell
cargo run -p x_codegen --bin xir-build -- compiler/codegen/examples/hello.xir target/c1/hello.xs
cargo run -p x_runtime --bin xrt-inspect -- target/c1/hello.xs
cargo run -p xhost -- target/c1/hello.xs
```

`hello.xir` 声明了一个可选接口。第一次激活在帧首写入恢复点并让出。第二次激活从帧中读出恢复点，向宿主记录 `Hello from XIR!`，然后完成。可以观察到一次 Iter、一次 Log、Activated，最后 Removed 的 unmapped 为真。

库单元和线单元都可单独生成 COFF 目标文件。

```powershell
cargo run -p x_codegen --bin xir-build -- compiler/codegen/examples/duration.xir target/c1/duration.obj
cargo run -p x_codegen --bin xir-build -- spec/xir-examples/fanout.xir target/c1/fanout.obj
```

## 从 X 源码运行三个示例

可直接用 `x build <源码或包目录> --out 目录` 编译，见 [E1 计数器](../../runtime/README.md#e1-计数器)。下面的 Windows PowerShell 命令展示分步流程，便于检查 XIR。先用 M3 降级，再把封闭的线单元逐个交给后端。库单元无需单独链接。

```powershell
cargo build --locked -p x -p x_codegen -p xhost
$sources = @('spec/examples/acme_canvas', 'spec/examples/photo_tools', 'spec/examples/fanout.x', 'spec/examples/perf_tuner.x', 'compiler/codegen/examples/local/fanout.x', 'compiler/codegen/examples/photo_tools.x')
foreach ($src in $sources) {
    ./target/debug/x.exe lower $src --out target/c1/demo
    if ($LASTEXITCODE) { throw "降级失败 $src" }
}
foreach ($unit in Get-ChildItem target/c1/demo/*.xir) {
    if (Select-String '^strand ' $unit.FullName -Quiet) {
        ./target/debug/xir-build.exe $unit.FullName "target/c1/demo/$($unit.BaseName).xs"
        if ($LASTEXITCODE) { throw "编译失败 $unit" }
    }
}
cargo run -p x_runtime --example relight -- target/c1/demo
cargo run -p x_runtime --example fanout -- target/c1/demo
cargo run -p x_runtime --example perf_tuner -- target/c1/demo/perf_tuner.PerfTuner.xs 30
```

- Relight 通过 MemCanvas 读画布，生成提亮草稿并提交。要观察可选端口的嵌套进入和逆序退出，可运行 `target/debug/xhost.exe target/c1/demo/acme_canvas.MemCanvas.xs target/c1/demo/photo_tools.relight.Relight.xs target/c1/demo/photo_tools.Journal.xs target/c1/demo/photo_tools.Monitor.xs`。
- Fanout 的两路本地服务将输入转为大写和小写，展示并行调用、预算与图层撤销。可以在命令末尾追加自己的字符串。示例不发送网络请求。
- PerfTuner 用 Rust 宿主绑定模拟字段。帧率 30 时可以看到等待后逐项回滚，改为 72 时可以看到写入保留到拆出。跨进程共享内存由 M6 接入。

## 输出与接入

- 前端可将通过 `x_lower` 检查的 `&x_xir::Unit` 交给 `x_codegen::build(unit, path)`。调用前检查前端诊断、降级诊断和 `invalid`，跳过 `unit.library`。仅有单元数据的后端无法区分用户写的断线和降级因 X1101 生成的占位断线。
- 有工具的线用 `x_codegen::build_with_tools(unit, path, Some(doc))`，`doc` 是要写进 `单元名.tools.json` 的全部字节，镜像里只记它的 SHA-256。写文件由调用方做，两边要用同一份字节，末尾的换行也算。没有工具的线和 XIR 0.1 的单元不记。`build` 等于传 `None`。命令行上写成 `xir-build 输入.xir 输出.xs 工具说明.tools.json`。
- `x_codegen::read_unit(text)` 读取文本。`x_codegen::object(unit)` 和 `build` 都会执行 XIR 校验。`.obj` 包含函数和常量，保留原生与宿主适配符号，不含线描述符，无法直接织入。
- XIR v0.1 生成 [ABI v5](../../runtime/abi/src/v5.rs)，v0.2 生成 [ABI v6](../../runtime/abi/src/v6.rs)。唯一导出为 `x_strand_v0`，头部记录状态与帧布局、接口指纹、类型表、端口、工具、during、act 和膜字段。镜像内的适配器把调用转发到宿主，无需解析 DLL 导入。未知 extern 或已知原生函数签名不符会在链接前报错。
- `x_codegen::build_v4` 和 `xir-build --abi-v4` 保留旧版的无状态子集。v4 不能表示的功能会返回错误。v4 只接受 XIR 0.1。三个版本都可加载，v4 端口只能与 v4 绑定，v5 与 v6 通过宿主互调。
- `x_link` 自己把目标文件写成镜像（`compiler/link/src/pe.rs`），只支持线用得到的：没有导入、没有展开表、一个导出。排法和 LLD 一样，结果逐字节相同。环境变量 `X_RUST_LLD` 写了 rust-lld 的绝对路径时改用它，用来对照。镜像先写在独立的临时目录里，完成 PE 检查后才替换目标文件。运行时仍执行装载和描述符检查。

## 调用约定

按 [XIR 第 8 节](../../spec/xir.md) 的约定，每次调用都先传当前宿主上下文。单个返回值走 Win64 返回寄存器。多返回值由调用方再传一个结果区地址，每个结果占 8 字节，按机器类型读写低位。直接调用、间接调用和原生适配器遵循相同约定。宿主适配器先接收上下文，接着是必要的端口和成员序号（i32，按各自声明顺序从 0 计），最后是 XIR 指令上的值参数。


v6 扩展表包含一行 FEATURES 和按地址查找的 FUNCTION 行。FEATURES 的低位表示显式声明的 `stateless`。FUNCTION 记录宿主可调用的入口用途、帧大小和对齐。链接时关闭相同代码折叠，避免用途不同的函数共享地址。`step local` 只允许直接调用，不发布动态入口。带等待格的指令使用新增操作号，参数区中的返回值 3 或 -3 表示尚未完成。可用 [三线示例](../../runtime/README.md#w1-可等待的调用) 联调。

v5 使用 [操作号表](../../runtime/abi/src/v5.rs)及 6 个 64 位字。值按位传递，调用结果写回头两个字。非零分派状态使生成代码立即陷入，宿主根据当前调用区分 `fail` 和 `cancel`。状态码与 XIR 层的 `pay`、`call` 等返回值独立。每次执行 `slot` 都重新清零，包括循环回边。

`native.fmt_f32`、`native.fmt_f64`、`native.str_trim`、`native.str_upper`、`native.str_lower` 委托给 [x_native](../../std/native/src/lib.rs)，字符串由指定主人持有。另兼容手写 perf_tuner.xir 使用的 `std.fmt.f32` 和 `std.text.concat3`。这两个兼容入口返回本次调用的临时值。

[T3 原生函数](../../spec/std.md) 使用同一套适配器。数学、解析小数、时钟的结果按单值 ABI 返回。String 参数传入地址，宿主先读取指针和长度，再复制 UTF-8 文本。旧的双返回值函数仍通过隐含结果区返回。v5 和 v6 共享的新操作号追加在已发布的 v6 等待操作之后，保证旧镜像编号稳定。文字处理的 `native.text_is_letter` 等七个只用于 XIR 0.2，`text_graphemes` 返回 `List[String]` 的表头。见 [Calculator](../../runtime/host/demo/calculator.x)。

## 生成的代码怎么变快的

- 打开了 Cranelift 的优化（`opt_level=speed`）。
- 只被整格读写或整段复制、地址没有交给别人的栈槽拆成变量，放进寄存器（`src/regs.rs`）。超过 256 字节或 16 格的不拆。留在栈上的只清零接着没有写满的部分。
- 复制、清零、比较内存一次 8 个字节（`src/mem.rs`）。写死的长度不超过 128 字节时一句句展开。
- 降级自己生成的短小辅助函数（取下标、取长度等，不超过 16 条指令，没有循环和源码位置）在调用处展开。断线时报的仍是调用处那一行。
- `native.math_sqrt` 直接用处理器的开平方指令，不调用宿主。XIR 里仍是一次普通的调用。

比较快慢用 `tools/bench`。
