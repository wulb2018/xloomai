# 受信原生目标第 1 版

`x native` 复用 X 的词法、布局和语法，单独检查一个系统文件。命令只把检查完成的操作序列写到 stdout。它不链接、不运行、不装载动态库，也不改变 `x build`、普通线、`native fn`、网络放行或镜像 ABI。输入文件、生成的 JSON 以及包声明均不能赋予信任。部署方须独立确认源码、目标、依赖、分配器和执行环境。需要宿主限制的普通程序不能靠该入口取得本机权限。

```text
x native spec/native-examples/threads.x --target x86_64-pc-windows-msvc
x native spec/native-examples/threads.x --target x86_64-unknown-linux-gnu
```

[同一个源文件](native-examples/threads.x) 的 Packet 在 Windows 的偏移为 0、4、8，大小 16。在 Linux 为 0、8、16，大小 24。独立入口 entry 返回这个大小。measure 的目标结果为输入乘二再加一。前端只检查和降级，原生链接、运行和客户端实测分别由 R33、L33 验证。用法或读取失败退出 2，源文件错误退出 1 并报告第一处位置，成功退出 0。

## 1　值、布局和函数

- 只接受无版本、无泛型的非空 record 和有函数体的普通 fn。顶层名字为互不重复的 ASCII 标识符，不能覆盖内置标量。字段按声明顺序使用 [C 自然对齐](c-abi.md)，可嵌入前面声明的结构。标量为 I8/U8、I16/U16、I32/U32、I64/U64、F32/F64 以及目标的 CLong。size_of、align_of 取结构名。拒绝零大小、循环和溢出。暂不按值跨边界传结构。
- 至少一个 pub fn，entry 若存在须公开且无参。返回值和至多八个普通参数都是 I64。工作线程入口为先前声明的私有函数，接收一个 I64，可另带一个 SharedAtomic 或 SharedMutex。无普通导入、方法、泛型、递归或动态调用。
- 函数体依序使用 const、无值操作和唯一末尾 return。名字不可复用。值参数为先前的名字或非负十进制 I64 常数。嵌套调用拆成多条 const。多参按名字匹配，输出时统一为下表顺序。操作名和选项名按位置解释。copy 只复制数字，add、sub、mul 的 left、right 按 64 位回绕。
- 普通线仍用按值交接和 together。这里不允许 wait、线字段、地址整数转换、外部指针或逃逸的资源。没有以用户输入拼接的指令或符号调用。

## 2　操作与生存期

| 操作与参数顺序 | 约束和效果 |
| --- | --- |
| allocate(allocator, bytes, align) | system_heap 或 caller_heap。常量 8 至 67108864 字节，按 8 至 4096 的二次幂对齐。分配后清零。调用者分配器由链接配置提供，缺失拒绝。保存原释放函数、上下文、长度和对齐，原路恰好释放一次 |
| transfer(owner)、drop(owner) | 无活跃借用才可移动缓冲。原名字立即失效。drop 消耗未借出的缓冲、TLS、原子或互斥量 |
| borrow(owner)、borrow_mut(owner)、release(slice) | 借用整个缓冲。可有多个读者，写者独占。release 只结束该份借用 |
| load(slice, offset)、store(slice, offset, value) | 小端 I64，常量字节偏移为八的倍数且容得下整个值。写需可写借用 |
| spawn(task, value)、spawn_shared(task, value, shared)、join(task) | 复制 I64。共享时只借用匹配的原子或互斥量，所有者在 join 前不能销毁。子线程不得释放该参数。join 消耗任务并返回 I64。线程退出包括 TLS 析构，禁止分离和自等 |
| mutex_new(value)、lock(mutex)、locked_load(guard)、locked_store(guard, value)、unlock(guard) | 锁保护单个 I64。持锁期间禁止再次上锁、发起或等待线程、创建或销毁外部资源。解锁消耗守卫，禁止跨等待 |
| tls_new(value)、tls_load(slot)、tls_store(slot, value) | 当前线程当前调用内的独立槽。线程池复用也要清理，不继承到子线程 |
| atomic_new(value)、atomic_load(cell, order)、atomic_store(cell, value, order)、atomic_add(cell, value, order) | 对齐的 64 位原子。加法是单次读改写，返回旧值。按 64 位回绕 |
| splat(value)、vector_add(left, right)、lane(vector, index) | 两个 I64 通道并行回绕，常量下标 0 或 1。只有确认目标支持时才能用向量指令，否则逐通道计算相同结果 |
| machine(instruction) | 受限 x86-64 指令仅 pause 或 lfence。无操作数，无栈或通用寄存器改写。不能代替原子同步 |

线程启动前的初始化先于子线程入口，子线程退出先于成功 join 后的操作。同一互斥量的释放先于后继获取。原子采用 C11 对应顺序，同一对象有单一修改顺序。relaxed 不发布其他数据。release_order 对应 release，acquire 读到对应发布或其释放序列时建立同步。acq_rel 用于读改写。seq_cst 操作另有一致全序。读只能选 relaxed、acquire、seq_cst，写只能选 relaxed、release_order、seq_cst，读改写允许全部五种。线程之间没有普通共享可写数据，仍须考虑业务顺序。

## 3　交给后端的合同

输出一个 UTF-8 对象，format 为 x-native-1，target 为完整三元组，unwind 为 forbidden。records 按源顺序列 name、size、align、fields，字段含 name、type、offset。functions 按源顺序列 name、export、params 名单、shared（第二参数类型或 null）、ops。后端必须从可信构建重建或复核这些条件。不可直接执行外来的 JSON。

每项包含 op、args（有序字符串，十进制数字按 I64 读）、line。显式项另含 out（新名字或 null）、result（是否保存返回值）、cleanup（新值对应的清理操作或 null）。返回值先保存，随后执行 implicit 为 true 的逆序清理，完成后才离开。工作线程借来的参数没有清理权。未取回的任务用 join_discard 等待退出并丢弃结果。

后端对成功创建的资源登记 cleanup。正常的 release、unlock、drop、join、join_discard 消耗对应登记，transfer 把登记迁到新名字。操作失败时不登记未创建的值，沿活跃登记逆序收尾，保留首错。已经消费的句柄不能因清理报错再释放。不能证明线程已退出时不得释放仍被借用的对象或卸载代码。外部入口使用目标 C ABI，符号和状态传输由后端包装，失败不得冒充正常 I64。禁止语言异常、系统异常或 panic 跨越边界展开。无法安全恢复的原生故障由进程边界处理。

## 4　无宿主检查目标

```text
x native spec/native-examples/minimal.x --target x86_64-unknown-none
x native spec/native-examples/arena.x --target x86_64-unknown-none --allocator caller
```

这里的目标名约定小端 x86-64 最小环境，不继承编译机器、Windows 或 Linux 的运行库。输出仍是中间描述。构建机上的编译器可使用标准库，目标程序不依赖 xhost、普通线、语言堆、系统线程或操作系统的加载器。

- 只允许一个函数 `pub fn entry() -> I64`，可另有布局记录。字段仅能是定宽整数和已定义记录。整数大小和对齐都是位宽除以 8，记录遵循第 1 节的自然对齐。禁用 CLong、浮点、未声明的调用、线程、原子、TLS、锁、向量和机器指令。
- 默认无堆。只接受数字常量、复制、整数加减乘、size_of、align_of。[最小程序](native-examples/minimal.x)的四字段偏移 0、2、4、8，每条 16 字节，返回 64。
- 仅在构建者显式选择 `--allocator caller` 时开放 allocate(caller_heap)、transfer、drop、借用和读写。拒绝 system_heap。分配器由启动环境链接提供，不能由 X 参数传入地址。[分配示例](native-examples/arena.x)分配 64 字节，地址按 16 字节对齐，末八字节写入 42，返回时先结束读借用再归还内存。分配失败不得访问缓冲或尝试系统堆。
- boot 字段列出 entry、stack_align（16 字节）、red_zone（false）、allocator（none 或 caller）、host（false）。启动器在调用指令前使栈顶 16 字节对齐，预留足够的可写栈，禁止依赖栈顶下方未分配区域。退出把返回值交给启动器。错误经独立失败出口，不得跨入口展开。
- R37 负责启动代码、链接、分配器实际地址和故障出口。链接期应核查无未声明的导入或隐式库依赖、代码和数据段边界、栈空间和入口。中断及处理器异常由启动环境接管。L37 在隔离环境核对产物、返回值及分配失败。操作序列检查不等于裸机启动或驱动验收。
