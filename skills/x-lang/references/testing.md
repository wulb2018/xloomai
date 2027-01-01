# 写测试

目录：1 句柄 · 2 假的提供方 · 3 先看草稿再提交的工具 · 4 时间 · 5 像模型那样调用 · 6 失败时怎么看 · 7 不能测的

测试文件名以 `_test.x` 结尾，和被测文件同目录，能直接用那里的一切名字，包括没写 `pub` 的。运行：`x test .`，只跑一部分用 `x test . -k "说明里的几个字"`。

## 1　句柄

| 写法 | 含义 |
|---|---|
| `const h = weave 线名` | 织入，得到句柄。只能写在 `test` 块里 |
| `h.工具(...)` | 调用工具 |
| `h.键.成员(...)` | 调用它用 `give 键` 提供的接口。`act` 前面写 `do` |
| `const r = fire h.工具(...)` 换行 `compensate none` | 调用 `uses fire` 的工具 |
| `const r = pay h.工具(...) within 1000tok` | 调用 `uses pay` 的工具，结果外面多一层 `Result` |
| `testing.remove(h)` | 提前拆出，要 `use std.testing` |

- **先织入提供方，再织入被测的线。** 反过来写，被测的线不激活，调用它的工具会让测试失败。
- 依赖都有时，`weave` 等织入体第一次执行完，再让当前可运行的 `during` 执行完或停在等时间处。前一阶段会推进虚拟时钟，后一阶段不会。测试要观察下一次定时唤醒就显式 `wait`。
- 句柄可以传给测试文件里的函数，参数类型写线的名字，或者写 `testing.Handle` 接受任何线。句柄不能放进列表，`h.键` 不能单独当作值。
- 每个测试有自己的线和时钟，互不影响。不用收尾，测试结束时自动拆出。

## 2　假的提供方

把外界包成接口，测试里用一根 `give` 同一个接口的线代替。假的线可以记下收到了什么，再通过自己的工具给测试看。

```pack shop/x.pack
pack shop @0.1.0
```

```x shop/shop.x
/// 收款服务。
pub interface Pay @1 {
    /// 收一笔钱，返回单号。
    /// amount: 金额，单位是分
    fn charge(amount: I64) -> Result[String, PayErr] uses fire
    /// 退掉一笔。
    /// order: 单号
    fn refund(order: String) uses fire
}

/// 收款失败的原因。
pub choice PayErr {
    /// 余额不够。
    declined
    /// 连不上。
    offline
}

/// 商店。
strand Shop @1 {
    need pay_service: Pay@1
    keep orders: List[String] = []

    /// 买一件东西，返回单号。连不上时隔一秒再试，最多试三次。
    /// price: 价格，单位是分
    tool buy(price: I64 in 1..=1_000_000) -> Result[String, PayErr] uses fire {
        var tries = 0
        while tries < 3 {
            set tries = tries + 1
            const got = fire pay_service.charge(price)
                compensate none
            match got {
                ok(order) => {
                    orders.push(copy(order))
                    return ok(order)
                }
                err(offline) => {
                    log("第 \{tries} 次没连上")
                }
                err(why) => {
                    return err(why)
                }
            }
            wait 1s
        }
        return err(PayErr.offline)
    }

    /// 一共卖了几件。
    tool sold() -> I64 {
        return orders.len()
    }
}
```

```x shop/shop_test.x
use std.testing
use std.time

/// 假的收款服务：前几次连不上，金额是 13 时拒绝。
strand FakePay @1 {
    /// 收款服务。
    give pay_service: Pay@1
    var failures: I64 = 0
    var seen: List[I64] = []

    weave {
        provide pay_service = self
    }

    fn charge(amount: I64) -> Result[String, PayErr] uses fire {
        seen.push(amount)
        if failures > 0 {
            set failures = failures - 1
            return err(PayErr.offline)
        }
        if amount == 13 {
            return err(PayErr.declined)
        }
        return ok("单号\{seen.len()}")
    }

    fn refund(order: String) uses fire {
        log("退掉 \{order}")
    }

    /// 接下来几次连不上。
    tool break_next(times: I64) {
        set failures = times
    }

    /// 收到过的金额。
    tool amounts() -> List[I64] {
        return seen
    }
}

test "买到了" {
    const fake = weave FakePay
    const shop = weave Shop
    const r = fire shop.buy(500)
        compensate none
    expect r == ok("单号1")
    expect shop.sold() == 1
    expect fake.amounts() == [500]
}

test "被拒绝时不重试" {
    const fake = weave FakePay
    const shop = weave Shop
    const r = fire shop.buy(13)
        compensate none
    expect r == err(PayErr.declined)
    expect fake.amounts().len() == 1
}

test "连不上时隔一秒重试" {
    const fake = weave FakePay
    const shop = weave Shop
    fake.break_next(2)
    const start = time.monotonic()
    const r = fire shop.buy(7)
        compensate none
    expect r == ok("单号3")
    expect time.monotonic() - start == 2s
}

test "模型传错参数" {
    weave FakePay
    const shop = weave Shop
    expect testing.call_json(h: shop, name: "buy", args: "{\"price\": 0}").is_err()
    expect testing.call_json(h: shop, name: "sell", args: "{}") == err(testing.ToolErr.no_tool)
    expect testing.call_json(h: shop, name: "sold", args: "{}") == ok("0")
}

test "服务不在时用不了" {
    const fake = weave FakePay
    const shop = weave Shop
    testing.remove(fake)
    expect testing.call_json(h: shop, name: "sold", args: "{}") == err(testing.ToolErr.inactive)
}
```

### 现成的假文件夹、假程序、假网络

`std.testing` 提供以下假线。

| 线 | 被测的线要这样写 | 工具 |
|---|---|---|
| `testing.FakeFolder` | `need folder: fs.Folder@1` | `put(path:, body:)`、`put_bytes(path:, data:)` 放文件，`content(path)` → `Option[String]`，`paths()` → `List[String]`，`read_only()`，`fail_next(why)` |
| `testing.FakeSystemFolder` | `need folder: system.Folder@1` | 先 `weave testing.FakeFolder as storage` 布置文件。`fail_next(why)` 指定一次 `system.SystemErr` |
| `testing.FakeSystemProgram` | `need program: system.Program@1` | `answer(output)` 与 `fail_next(why)` 按顺序交付 `system.ProcessOutput` 与 `system.ProcessFailure`，用 `calls()` 查请求。没有准备时返回 `other("unplanned")` |
| `testing.FakeProgram` | `need program: process.Program@1` | `answer(out)`、`answer_failure(code:, message:)`、`fail_next(why)` 依次准备每次运行的结果，`calls()` → `List[process.Call]` |
| `testing.FakeTerminal` | `need term: cli.Terminal@1` | `type_in(s)` 准备输入，用完以后再读就是结束；`be_terminal()` 以后 `is_terminal()` 是 `true`；`output()`、`errors()` → `String`，`output_bytes()` → `Bytes` |
| `testing.FakeHttp` | `need http: net.Http@1` | `answer(part:, res:)`、`refuse(part:, why:)` 按网址里的一段准备回答，`slow_down(by)`，`requests()` → `List[net.Request]` |
| `testing.FakeLive` | `need live: net.Live@1` | `answer(part:, chunks:)` 准备一块一块的正文，`answer_bytes(part:, chunks:)` 用字节准备，`answer_with(part:, res:)` 准备别的状态码，`break_off(part:, chunks:, why:)` 给几块以后断开，`refuse(part:, why:)`，`slow_down(by)` 每块等这么久，`requests()` |

`testing.FakeEvents` 提供 `events: system.Events@1`，用 `advance(delta)` 推进时间，`fail(id:, cause:)` 让一次等待失败。没有 `net.Socket` 的假线，自己写（`network.md` 第 4 节）。

依赖按键的名字配对。被测的线里键叫别的名字，或者要两个文件夹时，织入时换名字：`weave testing.FakeFolder as photos` 提供的就是 `photos`。句柄上调用接口的成员仍写原来的键：`p.folder.read_text("a.txt")`。自己写的假线只有一个 `give` 时也能这样换；没有 `give` 或者有几个时报 X0470。

测 `need files: system.Folder@1` 时，先 `const disk = weave testing.FakeFolder as storage`，再 `const f = weave testing.FakeSystemFolder as files`，最后织入被测线。用 `disk.put`、`disk.content` 准备和查看文件。使用同一 `storage` 的各根假线共享文件。`f.fail_next(why)` 只影响本线，后一次覆盖前一次。`place` 和 `can_write` 不消耗错误。指定的错误原样返回，跳过底层操作。底层自己的错误按 `system.from_fs` 转换。

```pack album/x.pack
pack album @0.1.0
```

```x album/album.x
use std.fs

/// 备份文字说明。
strand Backup @1 {
    need photos: fs.Folder@1
    need backup: fs.Folder@1

    /// 抄一张。
    /// path: 照片
    tool save(path: String) -> Result[Unit, fs.FsErr] uses fire {
        const body = photos.read_text(path)?
        fire backup.write(path: path, data: body.bytes())?
            compensate none
        return ok(())
    }
}
```

```x album/album_test.x
use std.testing

test "抄过去了" {
    const src = weave testing.FakeFolder as photos
    const dst = weave testing.FakeFolder as backup
    const b = weave Backup
    src.put(path: "猫.txt", body: "喵")
    fire b.save("猫.txt")?
        compensate none
    expect dst.content("猫.txt") == some("喵")
}
```

```pack notes/x.pack
pack notes @0.1.0
```

```x notes/notes.x
use std.fs

/// 笔记。
strand Notes @1 {
    need folder: fs.Folder@1

    /// 加一行。
    /// line: 内容
    tool add(line: String) -> Result[Unit, fs.FsErr] uses fire {
        fire folder.append(path: "笔记.txt", data: "\{line}\n".bytes())?
            compensate none
        return ok(())
    }
}
```

```x notes/notes_test.x
use std.fs
use std.testing

test "加两行" {
    const f = weave testing.FakeFolder
    const n = weave Notes
    fire n.add("一")?
        compensate none
    fire n.add("二")?
        compensate none
    expect f.content("笔记.txt") == some("一\n二\n")
}

test "用户只放行了读" {
    const f = weave testing.FakeFolder
    const n = weave Notes
    f.read_only()
    const r = fire n.add("一")
        compensate none
    expect r == err(fs.FsErr.denied("笔记.txt"))
}
```

测试里可以写 `?`：遇到错误时测试失败，并说出是什么错误。

## 3　先看草稿再提交的工具

返回 `Preview[T]` 的工具，在测试里 `const d = h.工具(...)` 只执行 `draft`，得到 `testing.Draft[T]`：

- `d.value`：草稿的内容。比较、传给函数都用它，不要直接用 `d`（X0320、X0322）；
- `d.approve()`：像用户同意了那样提交，执行 `apply`。结果是 `Result[Unit, testing.ApproveErr]`：做成了是 `ok(())`；`apply` 里的 `?` 遇到错误是 `err(failed(message))`，做过的已经撤回；已经提交过、线已经拆出是 `err(gone)`。

不提交的草稿在测试结束时作废。`testing.call_json` 不能提交草稿，对这种工具总是得到 `failed`。

```pack todo/x.pack
pack todo @0.1.0
```

```x todo/todo.x
/// 待办。
strand Todo @1 {
    keep items: List[String] = []

    /// 记一条。
    /// what: 要做的事
    tool add(what: String) {
        items.push(copy(what))
    }

    /// 还没做的事。
    tool left() -> List[String] {
        return items
    }

    /// 删掉带这个词的事。先列出要删哪几条。
    /// word: 要找的词
    tool clear(word: String) -> Preview[List[String]] {
        draft {
            return items.filter(|i| i.contains(word))
        }
        apply(hit) {
            set items = copy(items.filter(|i| not hit.contains(i)))
        }
    }
}
```

```x todo/todo_test.x
test "同意以后才删" {
    const todo = weave Todo
    todo.add("买菜")
    todo.add("跑步")
    todo.add("买书")

    const d = todo.clear("买")
    expect d.value == ["买菜", "买书"]
    expect todo.left().len() == 3

    d.approve()?
    expect todo.left() == ["跑步"]
}
```

## 4　时间

测试里的时钟是虚拟的，从 2000-01-01 00:00:00 UTC 开始。所有代码都在等的时候，时钟直接跳到最早该醒的时刻，所以 `wait 24h` 立刻完成，结果也确定。要让时间过去，就在测试里 `wait`。

## 5　像模型那样调用

`testing.call_json(h: h, name: "工具名", args: "JSON")` 返回 `Result[String, testing.ToolErr]`，成功时是结果的 JSON。用它测“参数超出范围会被拒绝”。直接写 `h.工具(超出范围的值)` 会让测试失败，不会得到 `err`。`ToolErr` 的分支：`bad_args(message)`、`failed(message)`、`no_tool`、`inactive`。

## 6　失败时怎么看

退出码：0 全部通过；1 有测试没通过、没能运行，或者快照不同；2 命令写错了，或者源码有错误。一个也没选中时也是 0，要看最后一行的总数。`--json` 每个测试输出一行 JSON。一个测试最多运行 10 秒真实时间，`--timeout 秒` 可以改；超时多半是调用了永远不返回的工具。

**快照。** `x test . --update` 把每根线的工具说明存成 `_snapshots/线名.tools.json`，要提交。以后说明变了，测试会列出差别；是有意改的就再运行一次 `--update`，不要手改这个文件。

```text
FAIL shop/shop_test.x:46 买到了
  expect shop.sold() == 1  (shop/shop_test.x:52:12)
    shop.sold() = 0
  run again: x test shop/shop_test.x -k "买到了"
```

`expect` 会显示比较两边的值，所以写成 `expect r == ok(3)`，不要写成 `expect r.is_ok()`，失败时才看得到原因。被测的线 `fail` 或越界时测试总是失败，这是程序缺陷，不能当作预期的结果。

**`act` 的撤销会自动检查**，不用写代码：测试直接 `do h.键.成员(...)`、或者别的线调用过的 `act`，通过以后 `x test` 再看撤销得对不对。

- `after undoing an act the state is not what it was before`：`backward` 撤多了、撤少了或者加减写反了，改 `backward`，不要改测试。
- `an act has commutes, but undoing in another order gives another result`：多半是 `backward(old)` 把旧值整个写回去，盖掉了后来的改动。改成只撤自己那一份（`set total = total - n`）；做不到就去掉 `commutes`。
- 查不出来的：`backward` 里没有提到的字段，线 `do` 自己的 `act`。写了 `act` 就写一个测试，从外面调用它两次以上。

## 7　不能测的

真的网络和文件、`reweave`（宿主一律答 `denied`）、共享内存。把判断和计算写成普通函数，单独测它们。
