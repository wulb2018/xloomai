# 英文诊断和 macOS 宿主依赖检查

| 编号 | 检查 | 预期 |
|---|---|---|
| A1 | 修改前在 tools/fuzz 离线编译 release，用种子 1 跑 60 秒 | 记录 XIR 0.2 误报是否出现 |
| A2 | 修改后用同样参数重跑 | 正常拒绝不误报，退出 0 |
| A3 | 编译工作区并在 MSVC x64 跑 tools/os8/native.py | locked、order 都 rejected，默认和标量客户端通过 |
| A4 | 跑 tools/os1/reader.py | cancel 和 revoke 都通过 |
| A5 | 在 MSVC x64 跑 tools/abi/integration.py | 回调、SQLite 和目录观察通过，撤权取消只出现一次 |
| A6 | 搜索 tools 中旧版 XIR、嵌套、线程、撤权和原子操作的中文报错 | 无命中 |
| A7 | 检查 macOS 自动测试 | 缺宿主时仅跳过原六项和 example_programs_pass，其余通过 |
