# X11　私有内存数据库

在工作树根运行 `x run spec/abi-examples/sqlite sample --json`。该命令运行 [Example](client.x) 和 X 编写的 [Model](model.x)，不加载 SQLite。Model 是用于离线开发的有限状态模型，只实现本例的固定操作。若要验证真实系统库，另跑 [186](../../../tools/abi/sqlite/README.md)。R11 联调时排除 model.x，按 [Memory](api.x) 给 db 提供独立的原生适配。两者不得同时绑定，也不能在真实库失败时自动换成模型。

## 对接约定

- 仅允许私有 `:memory:` 库，禁用外部文件、ATTACH、扩展和任意用户 SQL。参照 186 以 READWRITE、CREATE、MEMORY 和 PRIVATECACHE 打开，先核实 main 没有磁盘文件名，设置并读回 temp_store=MEMORY。失败时释放部分初始化的对象。实际来源、系统版本和 25 个符号由提供方核验。
- 一次 sample 独占连接。所有语句从 prepare 取得，记录 owner 和本代正递增 serial。两者都是不透明编号，不能代替授权。提供方另行检查实例、调用方、代际和存活状态。禁止按原始指针或进程号生成可传递引用。模型每次重开推进连接代，最多同时 64 条语句，1024 行。真实提供方须在同一连接的串行执行范围内完成调用、列复制和错误提取。
- create、insert、rows、count 使用 [probe.py](../../../tools/abi/sqlite/probe.py) 中的固定建表、双参数写入、按 id 排序查询和计数。begin、commit、rollback 分别对应同名事务操作。参数从 1 开始，标签用 UTF-8 字节长度。绑定 text 和 blob 使用 SQLITE_TRANSIENT，零长度 BLOB 仍提供非空指针。reset 不清除绑定，复用另调 clear。第二个参数不绑定、显式 NULL 和空 BLOB 是三种输入。
- step 仅返回 done、已复制的 row 或 Failure。必须先看列类型再取长度和内容，在下一步、重置、释放之前复制。空 BLOB 允许读取指针为空，不可据此推断是 NULL。模型的 Cell 不携带借用指针，样例在关闭连接后才核对所有行。模型没有实现浮点、通用查询、并发写入或任意表结构。
- 首次失败时立即复制 stage、rc、primary、extended 和事务状态，未知字段用 none。不要从错误文本推断。finalize 即使再报错也消耗语句。try_close 遇到未释放语句返回 5 并保留连接，包括只准备未执行的语句。成功后不可再使用该连接。意外失败时 close 先释放剩余子项，事务仍活动时回滚，再关连接。旧编号必须无害。撤权、换线和调用中断时提供方同样要兜底，不能依赖 X 在断线后还能执行清理代码。
- 当前 X 的 resource 接口只支持一种借用编号和无返回值的 close，不能同时表达可失败的关闭和两级资源。此包用普通接口和显式父子校验，不能声称编译器已证明句柄不可伪造。通用原生实现须登记资源，不能把地址或需释放的对象伪装成调用期整数。

真实系统库的适配、调用和清理见 [R11 运行说明](../../../runtime/core/native/sqlite/README.md)。本目录的默认示例继续使用离线模型。

## 观察结果

`Report.verified()` 核对 8 个状态，行数依次为 0、4、4、5、4、5、4、5。重复 hello 在 step 返回 19，扩展码 2067，尚未自动提交。finalize 再报 19 后不能再释放。回滚后用同一连接插入 again。扫描中和只剩未执行计数语句时各有一次忙关闭。最终五行依次为 hello 与 4100ff80、中文与空 BLOB、unbound 与 NULL、空文本与 NULL、again 与 00。使用 JSON 时 Bytes 按 Base64 编码。模型不执行 186 的两条原生配置语句，原生侧 26 次准备和释放需独立核验。
