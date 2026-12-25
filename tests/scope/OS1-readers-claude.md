# OS1 X01　文件读取器与资源检查

由 A 验证语言与工具。参照 [文件合同 2.2](../../spec/fs.md)、[资源规则 7.3](../../spec/types.md)及 [示例](../../spec/examples/file_reader.x)。宿主实现和真文件关闭时序归 R01。

| 项 | 检查与预期 |
| --- | --- |
| XR1 | 示例 check、fmt、lower、build --json。键 files 的放行种类为 folder。与 system.Folder、fs.Folder 不同键共存，接口不可互为 give |
| XR2 | open 用 ? 或 else 取得，交错 read、read_at、position、set_position，同键再次打开。可把 ReadChunk 的 data 和 eof 作为普通值返回 |
| XR3 | 用已有 ReaderId、包装函数、同名自建接口、未解包结果取得 resource，报 X0713 |
| XR4 | 将绑定用于另一 Readers 键、取 .value、赋值、传参、套入 some 或捕获到并行项，报 X0714。不能把 close 嵌入表达式 |
| XR5 | close 后读、定位、重复关闭以及一条可继续的分支已关闭后复用，报 X0715。已返回的关闭分支不影响其它路径 |
| XR6 | 检查旧 Live、Socket 可用，普通 const 的既有语义不变。仅导入 std.system 不增加授权，资源绑定不会绕开调用者验证 |
| XR7 | 用 X 提供方核对 6 个成员、参数次序、返回类型及短读、读满和零容量。撤权、在途取消和文件对象替换须在真实提供方另验 |
