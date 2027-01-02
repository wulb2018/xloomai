# pick

一个命令行小工具：从标准输入里挑出有某段文字的行，或者统计它们。全部用 X 写成，可以接在管道里。

```powershell
Get-Content notes.txt | x run examples/pick -- cat
```

在 Windows 上运行 `x build examples/pick --exe pick.exe`，就能把它做成一个文件，交给没有安装 X 的人运行。

| 写法 | 作用 |
|---|---|
| `pick 文字` | 打印有这段文字的行。在终端里把找到的文字标成红色 |
| `-i`、`--ignore-case` | 不分大小写 |
| `-v`、`--invert` | 挑没有这段文字的行 |
| `-n`、`--number` | 前面加行号 |
| `-c`、`--count` | 只打印挑到几行 |
| `-s`、`--stats` | 只打印行数、词数、字数和最长的一行 |
| `--limit 数` | 最多挑这么多行，挑够就停 |
| `--help`、`--version` | 帮助、版本 |

退出码：0 挑到了，1 一行也没有挑到，2 参数写错了。

- [x.pack](x.pack) 的 `start Main.main` 说明程序从哪里开始，规则见 [run.md](../../spec/run.md) 第 3 节。
- [pick.x](pick.x) 用 `std.args` 读参数，用 `std.cli` 读写终端，用 `std.text` 处理文字。同一个字有两种存法时（`é` 可以是一个字符，也可以是 `e` 加附加符号）也找得到。
- [pick_test.x](pick_test.x) 用假终端测试，运行 `x test examples/pick`。
