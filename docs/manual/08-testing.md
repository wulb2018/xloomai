# 8　测试

测试写在文件名以 `_test.x` 结尾的文件里，和被测的代码放在同一个目录，用 `x test 目录` 运行。

测试不联网，时钟是假的，所以又快又稳定，每次结果都一样。

## 一个例子

被测的代码：一家店，付款失败时隔一秒再试一次。

```pack shop/x.pack
pack shop @0.1.0
```

```x shop/shop.x
/// 收款服务。
pub interface Pay @1 {
    /// 收一笔钱，返回单号。
    /// amount: 金额，单位是分
    fn charge(amount: I64) -> Result[String, PayErr] uses fire
}

/// 收款失败。
pub choice PayErr {
    /// 余额不够。
    declined
    /// 连不上。
    offline
}

/// 满 100 元减 10 元。
fn final_price(price: I64) -> I64 {
    if price >= 10_000 {
        return price - 1_000
    }
    return price
}

/// 商店。
strand Shop @1 {
    need cashier: Pay@1

    /// 买一件东西，返回单号。
    /// price: 标价，单位是分
    tool buy(price: I64 in 1..=1_000_000) -> Result[String, PayErr] uses fire {
        const amount = final_price(price)
        const first = fire cashier.charge(amount)
            compensate none
        if first != err(PayErr.offline) {
            return first
        }
        wait 1s
        const second = fire cashier.charge(amount)
            compensate none
        return second
    }
}
```

测试：

```x shop/shop_test.x
use std.testing
use std.time

test "满减" {
    expect final_price(9_999) == 9_999
    expect final_price(10_000) == 9_000
}

/// 假的收款服务，记下收过多少钱。
strand FakePay @1 {
    /// 收款服务。
    give cashier: Pay@1
    var failures: I64 = 0
    var amounts: List[I64] = []

    weave {
        provide cashier = self
    }

    fn charge(amount: I64) -> Result[String, PayErr] uses fire {
        if failures > 0 {
            set failures = failures - 1
            return err(PayErr.offline)
        }
        amounts.push(amount)
        return ok("A\{amounts.len()}")
    }

    /// 接下来几次连不上。
    tool break_next(times: I64) {
        set failures = times
    }

    /// 收过的钱。
    tool received() -> List[I64] {
        return amounts
    }
}

test "买到了，按满减以后的价格收" {
    const pay_desk = weave FakePay
    const shop = weave Shop
    const r = fire shop.buy(12_000)
        compensate none
    expect r == ok("A1")
    expect pay_desk.received() == [11_000]
}

test "连不上时一秒以后再试" {
    const pay_desk = weave FakePay
    const shop = weave Shop
    pay_desk.break_next(1)
    const start = time.monotonic()
    const r = fire shop.buy(500)
        compensate none
    expect r == ok("A1")
    expect time.monotonic() - start == 1s
}

test "价格超出范围时不执行" {
    weave FakePay
    const shop = weave Shop
    expect testing.call_json(h: shop, name: "buy", args: "{\"price\": 0}").is_err()
}
```

## 三种测法

**测函数。** 直接调用，用 `expect` 写应该成立的条件。把计算写成普通函数，就这样测，最简单。

**测线。** `weave 线名` 织入一根线，得到它的句柄，再用 `句柄.工具(...)` 调用工具。它需要的接口，由测试里的**假线**提供，所以要先织入假线，再织入被测的线。假线就是一根普通的线，也可以有自己的工具，用来布置场景、查看收到了什么。

依赖齐备时，`weave` 先等织入体第一次执行完。织入体里要等时间，测试时钟会往前走。接着，已经能进入的 `during` 会执行完或停在等时间的地方，期间时钟不再自动前进。比如 `during` 每隔 200 毫秒轮询一次，首次等时间时 `weave` 就能返回。要看下一次轮询，在测试里写 `wait 200ms`。

常用的假线标准库里有现成的：

| 假线 | 代替 | 怎么布置 |
|---|---|---|
| `testing.FakeFolder` | `fs.Folder` | `put` 放文件，`content` 看内容，`read_only` 改成只能读 |
| `testing.FakeTerminal` | `cli.Terminal` | `type_in` 准备输入，`output`、`errors` 看写出来的 |
| `testing.FakeProgram` | `process.Program` | `answer`、`answer_failure` 准备结果，`calls` 看收到的参数 |
| `testing.FakeHttp` | `net.Http` | `answer`、`refuse` 按网址准备回答，`slow_down` 变慢，`requests` 看收到的请求 |
| `testing.FakeLive` | `net.Live` | `answer` 一块一块地给，`answer_bytes` 用字节给，`answer_with` 换状态码，`break_off` 中途断开 |
| `testing.FakeSystemFolder`、`testing.FakeSystemProgram` | `system.Folder`、`system.Program` | 见下面 |
| `testing.FakeEvents` | `system.Events` | `advance` 让时间往前走，`fail` 让一次等待失败 |

它们都有 `fail_next` 或 `refuse` 这样的工具，用来试出错的情况。WebSocket 没有现成的假线，写法见[第 9 章](09-network.md)。

下面这根线从文件夹里读说明。

```pack notes/x.pack
pack notes @0.1.0
```

```x notes/notes.x
use std.fs

/// 笔记。
strand Notes @1 {
    need folder: fs.Folder@1

    /// 说明有几个字节。
    tool size() -> Result[I64, fs.FsErr] {
        return ok(folder.read_text("说明.txt")?.len())
    }
}
```

```x notes/notes_test.x
use std.fs
use std.testing

test "有说明，没有说明" {
    const f = weave testing.FakeFolder
    const n = weave Notes
    expect n.size() == err(fs.FsErr.missing("说明.txt"))
    f.put(path: "说明.txt", body: "abc")
    expect n.size() == ok(3)
}
```

`Notes` 看到的就是这个假文件夹。它写过的内容，用 `f.content("说明.txt")` 看。

`Notes` 里的依赖叫 `folder`，和假文件夹提供的名字一样，所以直接配上了。叫别的名字时，织入时换一个：依赖写的是 `need docs: fs.Folder@1`，测试里就写 `weave testing.FakeFolder as docs`。要两个文件夹也这样，各换一个名字。

如果依赖是 `need docs: system.Folder@1`，先写 `const disk = weave testing.FakeFolder as storage`，再写 `const docs = weave testing.FakeSystemFolder as docs`，最后织入被测线。用 `disk.put` 准备内容，用 `disk.content` 查看结果。普通的内存文件错误经 `system.from_fs` 转换，来源为 `unknown`。

要试一试程序能否区分只读授权和操作系统拒绝，给 `docs.fail_next(why)` 传入对应的 `system.SystemErr`。下一次读写会直接得到这个错误，文件保持原样。之后的操作又会访问内存文件夹。测试不需要放行真实目录。

测 [第 12 章](12-files.md) 的 `Version` 时，用 `const p = weave testing.FakeSystemProgram as app`。用 `p.answer(output)` 安排一次程序结果，用 `p.fail_next(why)` 安排一次调用失败。两种结果按准备的顺序交付。用 `p.calls()` 查看实际收到的请求，能检查超时后有没有意外重跑。测试期间不会启动外部程序。

**像大模型那样调用。** `testing.call_json` 用 JSON 传参数，会先检查范围。用它测“不合规定的参数会被拒绝”。

## 先看草稿的工具

返回 `Preview` 的工具（[第 6 篇](06-effects.md)）在测试里也分两步。调用它只得到草稿，什么都还没有改；`d.value` 是草稿的内容，`d.approve()` 等于用户点了“同意”：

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

提交也可能失败，例如 `apply` 里写文件写不进去，所以 `approve()` 后面写 `?`：失败时这个测试不通过，并说出原因。

## 时间

测试里的时钟是假的。所有代码都在等待时，时钟直接跳到下一个该醒的时刻，所以 `wait 24h` 也是立刻完成。

## 没通过时

```text
FAIL shop/shop_test.x:40 买到了，按满减以后的价格收
  expect r == ok("A1")  (shop/shop_test.x:45:12)
    r = {"err": "declined"}
    ok("A1") = {"ok": "A1"}
  run again: x test shop/shop_test.x -k "买到了，按满减以后的价格收"
```

会显示哪一行不成立、当时的值，以及只重跑这一个的命令。

## 自动检查撤销写得对不对

`act` 的 `backward` 写错了，平时看不出来，等到插件拆掉时数据才会乱。所以只要测试里调用过 `act`，`x test` 就会在通过以后多做一步：全部撤销，看字段有没有回到原来的值。不用另外写代码。

```pack counter/x.pack
pack counter @0.1.0
```

```x counter/counter.x
/// 计数。
pub interface Counter @1 {
    /// 加上一个数。
    /// n: 加多少
    act bump(n: I64) commutes
}

/// 计数的线。
strand Count @1 {
    /// 计数。
    give counter: Counter@1

    var total: I64 = 0

    weave {
        provide counter = self
    }

    act bump(n: I64) commutes {
        forward {
            set total = total + n
        }
        backward {
            set total = total - n
        }
    }

    /// 现在是多少。
    tool now() -> I64 {
        return total
    }
}
```

```x counter/counter_test.x
test "加两次" {
    const c = weave Count
    do c.counter.bump(2)
    do c.counter.bump(3)
    expect c.now() == 5
}
```

把 `backward` 写成 `total - n - 1`，测试就不通过：

```text
FAIL counter/counter_test.x:1 加两次
  after undoing an act the state is not what it was before: total of counter.Count was 0, and is -2 after the undo
```

写了 `commutes`（几次之间换个次序撤销也一样）的，做两次以上时还会换一种次序再撤一遍。常见的错是记下旧值、撤销时整个写回去，这样会把别人后来的改动也盖掉。

有两种情况查不出来，要自己写测试：`backward` 里完全忘了提的字段；线自己用 `do` 调用自己的 `act`。

## 工具说明的快照

工具的说明改了，大模型的用法可能跟着变。运行一次 `x test 目录 --update`，把现在的说明存成快照文件；以后说明有变化，`x test` 会列出改了哪里。确认没问题，再运行一次 `--update`。

快照放在模块目录的 `_snapshots` 里，文件名是 `线名.tools.json`，要和源码一起提交。

## 给脚本和 CI 用

- 退出码：0 全部通过；1 有测试没通过、没能运行，或者快照不同；2 命令写错了，或者源码有错误。
- 一个测试也没选中时，退出码也是 0。自动验收时要再看总数大于 0。
- `--json` 每个测试输出一行 JSON，最后一行是总数。
- 一个测试最多运行 10 秒真实的时间，用 `--timeout 秒` 改。假的时钟不算在里面。

## 测不了的

真的网络、文件和程序，共享内存，换新版本（`reweave` 在测试里总是被拒绝）。把其中的计算写成普通函数，单独测；换版本的过程，照[第 10 章](10-upgrade.md)的命令用 `xhost` 试。
