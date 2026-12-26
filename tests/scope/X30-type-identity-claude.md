# X30 发现的类型检查回归

- TI1 同时使用 std.json 与本地普通记录 Value。工具参数及返回值为本地 Value，函数内部 json.encode 应通过。只检查 service_monitor.x 和检查整个 spec/examples 的结论相同。工具参数实际含 List[json.Value] 仍报 X0409。
- TI2 两个模块的同名记录作泛型实参，第一种合法，第二种含不允许的函数或 Preview。调换字段顺序验证 JSON、remote 检查不漏项，复用同一实例不重复计入远程类型数。
- TI3 Part 含一个 I64，Pair 的左右两项均为 Part。膜字段 Pair 在 0、I64 在 8 应报 X0614，改为 16 通过。Pair 后再加 String 应报 X0612。递归错误不得死循环。
- TI4 多层记录每层包含两个相同的下层记录。布局计算不得按展开的字段总量重复遍历，尺寸超出 u64 应报 X0612，不能崩溃或回绕。
