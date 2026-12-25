# 目标 C 布局与 X 值类型

OS2 第一批，声明格式 1。`x abi` 以显式目标计算 C 结构体布局。输入是一份经人工核对或由工具生成的 JSON 声明。命令只读取这份文件，结果写到标准输出。它不执行头文件、加载动态库、申请资源或改变 `.xs` 的线 ABI。真正调用外部函数还要由适配器检查权限、参数、所有权与生命周期。

## 1　从一份声明生成三种文件

在仓库根目录使用编译出的 `x`。下列例子以 PowerShell 7 为例。声明见 [reference.json](abi-examples/reference.json)，对应 [reference.h](../tools/abi/reference.h) 中的两个结构体。

```powershell
$t = "x86_64-pc-windows-msvc"
$inputFile = "spec/abi-examples/reference.json"
x abi $inputFile --target $t
x abi $inputFile --target $t --emit x > target/records.x
x check target/records.x
x abi $inputFile --target $t --emit c-check > target/records.check.h
```

`--target` 必填。可选 `x86_64-pc-windows-msvc` 或 `x86_64-unknown-linux-gnu`。在任一平台均可生成两个目标的结果。`--emit` 只能指定一次。完成返回 0，声明有误或生成失败返回 1，参数、目标、读取或文件编码错误返回 2。失败时诊断写到标准错误，命令不输出半份结果。

| 输出 | 用法 |
| --- | --- |
| `json`（默认） | `version`、`target`、`records`。按输入顺序给出 C 与 X 名字、记录和字段的 `size`、`align`、每个字段的 `offset`、`type`、`count` 和 `x_type`。单位为字节，偏移相对直接包含字段的结构体。报告中非数组的 `count` 为 `null` |
| `x` | 生成带文档注释的 `pub record`。在内存中按独立 X 模块检查并格式化。X 记录保留字段的值和类型，不能把它的内存当作 C 结构体。固定数组用 `List[T] len N..=N` 表达，跨边界时仍须逐元素转换 |
| `c-check` | 生成 C11 编译期断言，需在原头文件之后包含。核对目标宏、字节和指针宽度、结构体大小和对齐、成员偏移、大小及兼容类型。数组还核对元素类型和长度。类型检查使用字段地址的 `_Generic`，不会读取空指针 |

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
