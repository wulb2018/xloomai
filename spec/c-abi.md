# 目标 C 布局、函数签名与 X 声明

`x abi` 以显式目标计算 C 结构体布局。格式 1 只描述结构体，格式 2 另含函数原型，见[第 4 节](#4函数声明格式-2)。输入是一份经人工核对或由工具生成的 JSON 声明。生成模式只读取声明文件，`--bind` 另读取两份清单，结果写到标准输出。它不执行头文件、加载动态库、申请资源或改变 `.xs` 的线 ABI。真正调用外部函数还要由适配器检查权限、参数、所有权与生命周期。

## 1　从一份声明生成四种文件

在仓库根目录使用编译出的 `x`。下列例子以 PowerShell 7 为例。声明见 [reference.json](abi-examples/reference.json)，对应 [reference.h](../tools/abi/reference.h) 中的两个结构体。

```powershell
$t = "x86_64-pc-windows-msvc"
$inputFile = "spec/abi-examples/reference.json"
x abi $inputFile --target $t
x abi $inputFile --target $t --emit x > target/records.x
x check target/records.x
x abi $inputFile --target $t --emit c-check > target/records.check.h
x abi $inputFile --target $t --emit c-header > target/records.h
```

`--target` 必填。可选 `x86_64-pc-windows-msvc` 或 `x86_64-unknown-linux-gnu`。在任一平台均可生成两个目标的结果。`--emit` 只能指定一次。完成返回 0，声明有误或生成失败返回 1，参数、目标、读取或文件编码错误返回 2。失败时诊断写到标准错误，命令不输出半份结果。

| 输出 | 用法 |
| --- | --- |
| `json`（默认） | `version`、`target`、`records`。按输入顺序给出 C 与 X 名字、记录和字段的 `size`、`align`、每个字段的 `offset`、`type`、`count` 和 `x_type`。单位为字节，偏移相对直接包含字段的结构体。报告中非数组的 `count` 为 `null` |
| `x` | 生成带文档注释的 `pub record`。在内存中按独立 X 模块检查并格式化。X 记录保留字段的值和类型，不能把它的内存当作 C 结构体。固定数组用 `List[T] len N..=N` 表达，跨边界时仍须逐元素转换 |
| `c-check` | 生成 C11 编译期断言，需在原头文件之后包含。核对目标宏、字节和指针宽度、结构体大小和对齐、成员偏移、大小及兼容类型。数组还核对元素类型和长度。类型检查使用字段地址的 `_Generic`，不会读取空指针 |
| `c-header` | 生成独立的 C11 结构定义、函数声明及布局断言，供适配器的调用方包含，见第 6 节 |

要让 C 编译器独立复核声明，在 `target/check.c` 写入下面两行。

```c
#include "../tools/abi/reference.h"
#include "records.check.h"
```

Windows 在 VS x64 开发者命令行用 `cl /std:c11 /W4 /WX /TC /c target/check.c /Fotarget/check.obj`。Linux 先按 Linux 目标生成同名校验头，再用 `cc -std=c11 -Wall -Wextra -Werror -pedantic -c target/check.c -o target/check.o`。只需要编译，不需要链接或运行。应使用与实际库相同的头文件、预处理宏和对齐选项。断言仅检查列出的字段，不能发现恰好不改变已核对布局的额外成员，也不能证明函数调用约定、所有权或权限。

## 2　声明格式 1

输入为 UTF-8，可带 BOM。顶层对象包含整数 `version` 和非空数组 `records`。结构体对象提供 C 的 typedef 名 `name` 和非空数组 `fields`。字段对象提供 `name` 和 `type`。两层都可以写 `x_name` 覆盖生成的 X 名字。字段可写正整数 `count` 表示一维固定数组。省略表示标量或单个记录，写 1 仍表示数组。不可写 `null`。不接受重复属性、未知属性或用数组代替对象。

```json
{
  "version": 1,
  "records": [
    {
      "name": "sample",
      "x_name": "Sample",
      "fields": [
        {"name": "delta", "type": "long"},
        {"name": "test", "x_name": "values", "type": "uint16_t", "count": 3}
      ]
    }
  ]
}
```

名字以 ASCII 字母开头，后面可用字母、数字、下划线，最多 128 字节。C 名不能是 C11 关键字。X 名不能是 X 保留字。结构体名不能覆盖支持的 C 标量或 X 预置名字。结构体之间、同一结构体的字段之间，分别按 C 名和 X 名检查重复。字段类型使用 C 名，允许前向引用，禁止按值循环。结构体最多嵌套 50 层。生成 X 文件时另受 [X 类型限制](types.md)约束。

| C 类型 | Windows x64 | Linux x86_64 |
| --- | --- | --- |
| `int8_t`、`signed char` 及对应无符号类型 | I8、U8 | I8、U8 |
| `int16_t`、`short` 及对应无符号类型 | I16、U16 | I16、U16 |
| `int32_t`、`int` 及对应无符号类型 | I32、U32 | I32、U32 |
| `long`、`unsigned long` | I32、U32 | I64、U64 |
| `int64_t`、`long long` 及对应无符号类型 | I64、U64 | I64、U64 |
| `ptrdiff_t`、`intptr_t`、`size_t`、`uintptr_t` | I64、I64、U64、U64 | I64、I64、U64、U64 |
| `float`、`double` | F32、F64 | F32、F64 |

对应无符号类型写 `uint8_t` 等或 `unsigned char`、`unsigned short`、`unsigned int`、`unsigned long long`。只接受表内拼写。指针宽整数只是数值，不能据此取得地址访问权。不支持原始指针、回调类型、位域、特殊对齐、压缩布局、联合体、枚举、柔性数组及 `long double`。

## 3　计算和核对

本批两个目标的已支持标量按自身大小对齐。逐字段向上对齐，记录对齐取字段对齐的最大值。尾部补齐到记录对齐。数组按含尾部填充的元素大小计算步长。乘法、加法、向上取整都检查溢出，单个 C 对象的计算上限为 `2^63 - 1` 字节，实际编译器或库可有更小上限。

| 参考类型 | Windows 的大小、对齐、偏移 | Linux 的大小、对齐、偏移 |
| --- | --- | --- |
| `abi_inner` | 12、4、[0, 4, 8] | 24、8、[0, 8, 16] |
| `abi_record` | 32、8、[0, 4, 16, 24] | 48、8、[0, 8, 32, 40] |

实测对照见 [Windows](../tools/abi/windows.json) 和 [Linux](../tools/abi/linux.json)。计算器不读取这些结果。普通 X 记录的布局仍按 [XIR 第 3 节](xir.md)。

## 4　函数声明格式 2

`version` 写整数 2。`records` 仍须给出，可为空数组，记录规则同第 2 节。`functions` 为非空对象数组，顺序决定生成的成员次序。格式 1 不接受 `functions`。格式 2 中函数和记录共用 C 名字检查与 X 名字检查，记录不能占用 X 接口名 `NativeApi`。函数和参数沿用 `name` 和可选的 `x_name`。C 类型用原名，不能用 X 别名。所有拼写都按白名单检查。

每个函数都要写 `abi`、`returns`、`params`。`abi` 只接受 `"c"`，分别采用目标平台默认的 Win64 或 System V AMD64 原型。`returns` 可为第 2 节的标量、记录或 `void`。`params` 是按 C 形参顺序排列的对象数组，无参数写 `[]`，生成 `(void)`。每项除名字外须写 `mode` 和 `type`。

| mode | type 与对应的 C 参数 | 生成规则 |
| --- | --- | --- |
| `value` | 标量或记录，按值传入 | 使用对应 X 值类型。结构体在边界逐字段转换 |
| `bytes` 或 `bytes_or_null` | `uint8_t` 对应 `const uint8_t *` | 必须写 `length`，值为紧随其后的长度参数的 C 名。只读，借用到本次同步返回，单位为字节。前者长度为零也要求有效地址，后者仅空时允许空指针 |
| `length` | `size_t` | 必须紧随对应输入。从 X 的 `Bytes` 长度导出，X 侧没有单独的长度参数 |
| `out` | 标量或记录 T 对应 `T *` | 至多一个，只配合 `returns: "int"`。适配器提供独立、非空、正确对齐的输出空间。状态码为零才可读取已完整初始化的值。成功交付 `ok(T)`，非零交付 `err(I32)`，不读输出 |
| `callback` | `byte_callback` 对应 `uint32_t (*)(void *, uint8_t)` | 仅一对同步回调，后跟上下文。只做 C 原型验证 |
| `context` | `void` 对应 `void *` | 必须紧随回调，存活到返回，不得保留。无 X 地址表示 |

只有字节输入能写 `length`。不支持变参、非默认调用约定、通用裸指针、可写缓冲或异步保留。声明方负责核对函数真实行为，尤其是指针保留期、成功码及输出初始化条件。

- `--emit json` 保留记录报告，`version` 为 2。`functions` 列出 `name`、最终 `x_name`、`abi`、`returns`、有序 `params`、C 函数指针类型 `c_type`、`x_signature` 和 `success_code`。没有输出参数时 `success_code` 为 null，返回值直接映射，void 对应 Unit。含回调的函数 `x_signature` 为 null。
- `--emit x` 在记录之后生成 `pub interface NativeApi @1`。成员保守地声明 `uses fire`。调用者仍须声明依赖，由获准的提供方实现。任何函数涉及回调时整份 X 输出失败，退出 1，不写半份接口。
- `--emit c-check` 在布局断言之后以 `_Generic` 检查每个函数地址与目标原型是否类型相容。应包含带完整原型的原头文件，C11 旧式无原型声明可能兼容多种类型。只编译可检查类型，不能验证链接符号可用性、参数含义、实际权限或调用生命周期。

### 4.1　复核三个例子

[functions.json](abi-examples/functions.json) 对应 `abi_transform`，[visit.json](abi-examples/visit.json) 对应 `abi_visit`。两者均使用 [reference.h](../tools/abi/reference.h)。[sum.json](abi-examples/sum.json) 对应下面的示例原型，无需链接。用第 1 节的目标生成各校验头，将三份都放在以下两行之后编译。

```c
#include "../tools/abi/reference.h"
int abi_sum(const uint8_t *input, size_t length, uint32_t *out);
```

```powershell
x abi spec/abi-examples/functions.json --target $t --emit x > target/transform.x
x abi spec/abi-examples/sum.json --target $t --emit x > target/sum.x
x check target/transform.x
x check target/sum.x
```

这两份 X 文件各自声明 `NativeApi`，分别使用。合并多个函数时应在同一份清单中列出。

### 4.2　核对资源统计与错误路径

[ledger.json](abi-examples/ledger.json) 描述 [ledger.h](../tools/abi/embedded/ledger.h) 中的 `ledger_snapshot`。在两个受支持的目标上，`ledger_status` 对应的 `int32_t` 与 int 类型相容。生成 `fn snapshot() -> Result[LedgerCounts, I32] uses fire`。实际适配器只在 `LEDGER_OK` 时交付五个计数，失败时不读取输出槽。示例没有暴露实例句柄。不能据此把 `ledger_handle` 当作任意 X 代码都可转交的普通数值。

| 改动 | 应当何时发现 |
| --- | --- |
| 将 out 类型写成 `ledger_counts *` | 声明解析报不支持，out 已经表示一层指针 |
| 复制 out 并另取名字，或把返回类型改成 `void` | 声明解析拒绝不明确的交付规则 |
| 将 out 改为 `value`，或将输出类型改为 `uint64_t` | 这两种写法各自可以描述另一种函数。对照实际头文件编译时原型断言失败 |
| 仅把某个计数从 `uint64_t` 换成 `int64_t` | 大小和偏移不变，C11 的字段类型断言失败 |

相同声明和目标应生成确定的输出。对两个目标分别生成三种格式，在各自宿主重复生成后比较。跨宿主时仅统一文本换行，不能把不同目标的产物混作同一个结果。

## 5　系统包绑定计划

`x abi` 的 `--bind` 模式接收 X08 的格式 2 声明和两份独立清单。它只检查声明，既不按清单寻找文件或访问网络，也不调用工具链、加载二进制或授予权限。示例的摘要为合成占位值，不能投产。

```text
x abi spec/abi-examples/sum.json --target x86_64-pc-windows-msvc --bind spec/abi-examples/sum-request.json spec/abi-examples/sum-offer.json
```

### 5.1　版本 1

系统包的可移植部分仍是普通 X 包。目标专用部分由包发布者随包单独交付[请求](abi-examples/sum-request.json)，库的提供者交付[库清单](abi-examples/sum-offer.json)。本命令不改变 x.pack、x.lock 或普通包的构建权限。字段均必填，对象不能写为数组，重复键和未知字段拒绝。参数错误、输入不可读退出 2，内容不合法或不相容退出 1，失败不产生部分计划。不能同时使用 --emit。

- 两边 version 和 adapter 均为整数 1。target 必须与命令行完全相同。publisher 和 library 为发布者、库的稳定身份，必须逐字相同。请求的 package、两种身份、权限名都用点分隔的 ASCII 标识符，总长 1–128，每段以字母开头，只含字母、数字和下划线。不能传路径。
- minimum 和 release 分别为最低版本和实际候选版本，均为无前导零的三段十进制 u64。复用 X 包版本规则，主版本相同且不低于最低版本，主版本 0 时次版本也要相同。候选只检验一个，拒绝后不另找本机库。两份 artifact 须锁定同一组 64 位小写十六进制 SHA-256。该步骤只核对声明中的摘要，不能证明文件真伪。
- isolation 取 trusted 或 worker，双方须一致。trusted 表示需要宿主先核实并明确批准同进程执行。worker 要求有操作系统隔离的独立进程。缺少所需隔离条件必须拒绝。不能自动改用 trusted。
- 库的 api 是独立的完整格式 2 声明。两份声明的目标布局和函数报告必须一致，包括间接类型、参数方向和空值规则。imports 和 exports 各按声明顺序逐个列出 symbol、permission、blocking 布尔值、lifetime。exports 另列 c_type，按 JSON 报告逐字核对。缺项、多项、调序及任何不一致均拒绝。blocking 为真时不得在 UI 线程或负责推进实例的线程执行。
- 适配器 1 只支持 lifetime 为 call 的同步值、输入字节和单输出。输入地址只在调用期借用，不得保存、回写或跨线程传递。输出由适配器分配，仅成功时复制。空缓冲可空性沿用模式声明，回调不在此版本内。普通包只能取得值和已声明的资源，不提供指针构造、地址解引用、整数转地址、函数表索引调用或寻找任意符号的语言入口。普通文件声明 native fn 仍报 X0164。

### 5.2　宿主边界

成功输出包含双方身份、协商版本、锁定摘要、隔离模式、去重排序后的 permissions、逐项 imports、完整 abi 和 authorized=false。计划是可伪造的普通数据。宿主须从可信来源重新核实包、发布者、适配器、目标、实际库与依赖闭包、摘要、导出和原型。装载前按实例、调用方和具体能力独立检查，撤权后阻止新调用，并等待进入库的调用全部退出再释放。版本或绑定变化时不得复用旧授权。R08 的静态适配器不自动执行该计划。实际装载、原始文件校验、依赖锁和隔离由 R09 验收。

## 6　C11 头文件、回调与反向入口

`--emit c-header` 生成独立的 C11 头文件。按目标检查指针和字节宽度，按依赖顺序写 typedef、定长数组、extern 原型和布局断言。同一文件可重复包含。采用默认目标调用约定，调用方不得另行指定打包或改变调用约定。C 符号必须避开目标头文件的保留名和宏。输出是给调用方的声明，不包含动态装载、导出实现或跳转到 X 线的地址。已有库另用 `--emit c-check` 在独立翻译单元包含原头后比对，避免重复定义结构体。

```text
x abi spec/abi-examples/visit.json --target x86_64-pc-windows-msvc --emit c-header
x abi spec/abi-examples/count.json --target x86_64-unknown-linux-gnu --emit c-header
x abi spec/abi-examples/exports.json --target x86_64-unknown-linux-gnu --emit c-header
```

### 6.1　从 X 调用同步回调库

[visit.json](abi-examples/visit.json) 的 byte_callback 是 `uint32_t (*)(void *, uint8_t)`，紧随一个 context。只允许原生调用线程在函数返回前同步调用。输入按字节顺序借用，回调不得保存指针、跨线程、重入同一条 X 线、等待自身或让异常越过 C 边界。不能确认这些条件就拒绝本模式。含回调的原声明仍不能生成普通 X 接口或通过适配器 1 的绑定检查。

[调用示例](abi-examples/count.x.in)把需要比较的字节作为值传入。[count.c](abi-examples/count.c) 使用本次调用独有的局部上下文，调用 [126 的 abi_visit](../tools/abi/reference.c)。长度大于 UINT32_MAX 时先返回 -2；成功只写一次输出。空输入返回零，零字节也是普通数据。X 不接触指针。复现时用相同目标生成 visit.h、count.h，分别对应 visit.json 和 [count.json](abi-examples/count.json)。以 count.json 运行 [R08 生成器](../runtime/core/native/README.md)，模块取 sample，头取 count.h。把 count.x.in 追加到生成的 sample.x，构建 sample.Counter。编译 adapter.c、count.c 和 reference.c，一起链接到静态适配宿主。按 R08 示例给 sample.Counter 的 api 放行，调用 count 并确认草稿，输入 `{"input":"AgAC/w==","needle":2}` 得到 `{"ok":2}`。使用完成后撤销并核对排空。

### 6.2　从 C 调用 X

[exports.json](abi-examples/exports.json) 描述 [180 适配器](../tools/abi/embedded/README.md) 的四个 C 入口。两目标上 int 对应 int32_t，句柄为 uint64_t。生成的头不定义应用自有的状态常量，数值约定沿用 [ledger.h](../tools/abi/embedded/ledger.h)。C 客户端使用生成头时仅补充原头里的 ledger_status、ledger_handle 别名及 LEDGER_ 常量。结构定义和函数原型只保留生成的那一份。

创建时先核实来源与绑定资格，再织入受信任镜像、激活并核验工具签名。句柄为适配器颁发的不透明编号，绑定创建线程、实例和代际。错误线程、未知工具、错签名、空输出、旧句柄、重复释放必须拒绝，不写输出。数字不能直接转换为线程、宿主或 X 对象指针。非空输出须由调用方保证有效、对齐、可写，不支持别名覆盖。适配器先在自己的缓冲区取得成功值，再逐字段复制。不得跨边界展开异常或泄露 X 内存。返回错误不能据此推断外部操作已回滚。现有样本由 Rust 适配器导出符号，状态和计算位于 [X 线](../tools/abi/embedded/state.x)，只验证单线程合同。

### 6.3　异步与撤销

异步订阅另走 R10 的受控提供方，不能冒充同步 context。注册时固定调用方、实例、键、代际、线程归属、生产者停止方法、容量、溢出行为和释放者。生产线程在准入与在途计数的同一临界区核验代际。进入后复制有界数据并排队，由拥有执行权的线消费。不得直接操作线字段。排队、消费和回传都检查同一代。满队列明确拒绝或按声明合并状态事件，不能吞掉终态。停止和完成只交付一个终态。

撤权、换线或释放先关闭旧代入口，再请求停产，拒绝迟到投递，同时归还已持有的对象。在回调内停止只登记请求，不能自等。由外部持有者确认所有生产者不再进入、在途回调退出、队列排空或取消和线程清理完成后，才释放上下文及库。不能证明停产时保留资源或整体回收原先隔离的进程，超时不能当作正常卸载。见 [174 双端验证](../tools/abi/LIFETIME.md)。

## 7　SQLite 资源关系

[私有内存库示例](abi-examples/sqlite/README.md)用独立 X 包表达父连接、子语句、列的复制和事务状态。默认只织入离线模型。真实绑定另由通用提供方接入，不能用第 5 节的调用期借用表示跨调用存活的 SQLite 指针。

## 8　目录变化扩展

[单批目录通知](abi-examples/watch/README.md)用同一份声明分别编译 Windows 和 Linux 提供方。X 只传等待时间，解码一批有界通知。已授权的目录和取消信号由宿主按调用借出。出现丢失时重扫，不能把通知当成完整变更日志。
