# 安装包许可清单验收范围

以下各项交测试员 A。用临时目录运行 tools/release/licenses.sh 即可，不需要制作完整安装包。

1. 对 Windows 工具链、Linux 工具链和 Windows IDE 分别生成清单，核对新增的三个 Wasmtime 依赖共用 cranelift-codegen 原文。三个 webview2-rs 依赖共用 MIT 原文。每组原文只写一次，所有使用者都要列出。
2. 只在桌面版清单中单列 Microsoft WebView2 SDK 1.0.3800.47，声明 BSD-3-Clause，核对原文和静态库摘要。两端独立工具链均不应列入该 SDK。
3. 在临时副本模拟版本不匹配、原文缺失、原文损坏、静态库摘要不同。检查脚本非零退出，不能用其他版本的原文补缺，也不能生成新批次的 SHA256SUMS。
