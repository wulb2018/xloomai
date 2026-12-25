# OS2 · 本机 C ABI 参照（126）

[接口](reference.h)和[实现](reference.c)供后续绑定复用。[运行程序](main.c)与实现分开编译、默认对齐、不开跨文件优化。范围是同目标 C 调 C，同步、同进程。没有验证 X 调用、动态装载、跨线程回调或反向导出。

## 复现

在仓库根目录运行，先建好 `target/`。Windows 使用 VS 2022 x64 Developer PowerShell 7，Linux 使用 Bash。两端程序均自行核对预期结果，失败返回非零。请先检查退出状态，再比较输出。

```powershell
Push-Location target
cl.exe /std:c11 /W4 /WX /O2 /TC ../tools/abi/main.c ../tools/abi/reference.c /Fe:abi-win.exe
if ($LASTEXITCODE) { throw 'compile' }
./abi-win.exe > abi-win.json
if ($LASTEXITCODE) { throw 'run' }
Pop-Location
```

```bash
cc -std=c11 -Wall -Wextra -Werror -pedantic -O2 tools/abi/main.c tools/abi/reference.c -o target/abi-linux &&
target/abi-linux > target/abi-linux.json
```

将两份输出放在同一个 `target/` 后运行 `python tools/abi/compare.py target/abi-win.json target/abi-linux.json`。结果字段不同会报错。宽度和布局按字段列出差异，和已保存的 [diff.json](diff.json) 比较可发现布局改变。回归时也要对照每端的完整快照，避免两端同时变化被忽略。

## 2026-12-25 实测

[Windows x64](windows.json) 用 MSVC 19.44.35214，[WSL Ubuntu x86_64](linux.json) 用 GCC 15.2.0。每端重复两遍，端内字节相同。另用 /Od 和 -O0 分别复核，结果与各自优化版相同。位宽按 sizeof × CHAR_BIT 计算，long double 包含存储填充。大小、对齐和偏移均以字节计，各偏移相对其直接包含结构体。

| 项 | Windows | Linux |
|---|---:|---:|
| long / long double / wchar_t 位数 | 32 / 64 / 16 | 64 / 128 / 32 |
| 数据指针 / 函数指针 / size_t 位数 | 64 / 64 / 64 | 64 / 64 / 64 |
| abi_inner 大小 / 对齐 | 12 / 4 | 24 / 8 |
| tag / delta / code 偏移 | 0 / 4 / 8 | 0 / 8 / 16 |
| abi_record 大小 / 对齐 | 32 / 8 | 48 / 8 |
| id / inner / scale / flags 偏移 | 0 / 4 / 16 / 24 | 0 / 8 / 32 / 40 |

`abi_transform` 按值接收和返回外层结构，比较各字段，禁止比较未初始化的填充。`abi_visit` 的长度单位为字节，输入仅借用，回调与上下文由调用方持有到返回，接口不保留指针。非空指针须指向足够长的有效存储。同步按顺序传入 `41 00 FF 80 42`（十六进制）。本例状态初值 7，每次乘 31 加字节，返回新状态。两端均执行 5 次，最终 260682011，输出和 269371387。空指针零长度成功写 0，空指针非零长度返回 -1，输出哨兵 99 不变。两种边界均不调用回调。
