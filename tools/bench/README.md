# X 和 Go 比快慢

同一个小程序，X 和 Go 各写一份，算法一样，输出必须一样。量四样：运行时间、处理器时间、内存峰值、编译时间。最近一次的结果和分析在 [REPORT.md](REPORT.md)。

## 怎么跑

要先有 `x` 和 `xhost`（`tools/release/pack.sh` 编译出来的，或者 `cargo build --release`），电脑上还要有 Go。不联网。

```
cd tools/bench
cargo build --release --offline
target/release/x_bench --quick          # 一分钟以内
target/release/x_bench                  # 完整的一遍，几分钟
target/release/x_bench --only sort,json # 只跑这几个
target/release/x_bench --out 结果.md     # 表格另外写进文件
```

跑的时候别同时编译或跑别的测试，不然数字会偏大。输出不一样、程序失败时退出码是 1。

## 怎么量的

- 每个程序跑几遍（完整 5 遍，`--quick` 3 遍），时间、处理器时间、内存各取最小的一遍。
- X 的程序是一根线，由 `xhost` 织入后调用它的 `run` 工具。启动 `xhost` 要的时间用一个什么也不做的程序单独量，各项都减去它；Go 也一样。表里第一行就是启动的时间。
- 内存是整个进程的峰值，没有减去启动时的。
- 编译时间：X 用 `x build --offline`，每次从头编译。Go 用 `go build`，标准库用编译好的，程序自己每次重新编译（在副本末尾加一句不同的注释）。
- Go 固定编译成 64 位（`GOARCH=amd64`）。

## 加一个程序

`x/名字.x` 里写一根叫 `Bench` 的线，工具 `run(n: I64) -> String`；`go/名字/main.go` 从命令行读 `n`，打印同样的文字。再在 `src/main.rs` 的 `CASES` 里加一行，完整的规模按 X 跑一两秒来定，`--quick` 的不到半秒。
