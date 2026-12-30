# 离线补充的许可原文

仅适用于下列版本。升级时重新核对源码和原文，更新 licenses.sh 中的版本和 SHA-256。

| 文件 | 组件及版本 | 原文来源 |
|---|---|---|
| wasmtime.txt | cranelift-assembler-x64 0.132.3、cranelift-bitset 0.132.3、wasmtime-internal-core 45.0.3 | [Wasmtime LICENSE](https://github.com/bytecodealliance/wasmtime/blob/84f1cbebd7e68ad6385f3438b12cf8b8f10d2f08/LICENSE)，与同一提交的 cranelift-codegen 0.132.3 自带文件相同，保留末尾空行 |
| webview2-rs.txt | webview2-com 0.39.1、webview2-com-sys 0.39.1、webview2-com-macros 0.8.1 | [com 和 sys 的 MIT 原文](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE) 和 [macros 的 MIT 原文](https://github.com/wravery/webview2-rs/blob/dffa41a8a46d3f5565eefbff2de57d38d399f158/LICENSE) 相同 |
| microsoft-webview2-sdk.txt | Microsoft WebView2 SDK 1.0.3800.47 | [NuGet 许可证页](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License)，去除行尾空格。仅 Windows x64 IDE 静态链接 webview2-com-sys 0.39.1 中的 x64/WebView2LoaderStatic.lib，单独列为 BSD-3-Clause |
