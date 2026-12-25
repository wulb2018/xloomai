# R10 独立验收范围

按 spec/c-abi.md 第六节、runtime/core/native/reverse.md。入口为 x_runtime::callbacks、Runtime::subscribe_callback 和 x_agent::export，示例在 runtime/core/native/reverse.py。

1. 两端真实 C 线程，栈数据复制与二进制边界，空、超长、满、消费后重新投递；不同 Runtime、实例、键、代际隔离。并发停止和正常完成仅一次终态，满时仍可停。
2. 同键替换、撤销、换线、故障、拆出及订阅析构，覆盖复制、排队、消费和回传时序。停止请求不自等。迟到生产线程必须先返回、再 join、最后释放库和上下文。缺确认不得卸载。
3. 从 exports.json 生成目标头，用真实 C 调用两个 X 实例。错误源、签名、线程、工具、空输出、旧句柄、重复释放与重入拒绝，检查输出哨兵、实例独立、清理计数和外部副作用边界。
