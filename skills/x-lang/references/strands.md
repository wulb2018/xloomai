# 线的进阶

目录：1 线什么时候开始和结束 · 2 可选的依赖 `during` · 3 可撤销的操作 `act` · 4 要么都做、要么都不做 `trial` · 5 等待与 `hold` · 6 同时做几件事 `together` · 7 先看草稿再提交 `Preview` · 8 换版本时迁移状态 · 9 和别的程序共享内存 `membrane` · 10 等忙完再做 `after quiet`

大多数应用只用得到第 1、5、6 节。别的先确认真的需要再用。

## 1　线什么时候开始和结束

- 必需的依赖都在，线才**激活**：先求 `var` 的初值，再执行 `weave` 块。某个必需的依赖离开，线就停用；回来以后再激活一次。
- `var` 每次激活重新开始，`keep` 只在第一次求初值。
- 线停用、拆出时，做过的可撤销操作（`do`）按相反的顺序自动撤回，不用写清理代码。
- 依赖按**键的名字**、接口、版本配对，两边的键要同名。没配上时线不激活，宿主说 `missing dependency 键`。一根线只能有一个 `weave` 块。
- `fail("原因")`、列表越界、除以零、算术溢出会让整根线**断线**：停下，并撤回做过的操作。原因开头是出错的文件和行号，例如 `ledger.x:42：列表的下标越界`，先看那一行。可以预料的失败要返回 `Result`，不要 `fail`。

## 2　可选的依赖 `during`

`need 键: 接口@版本 optional` 的依赖可能不在，所以只能在 `during 键 { }` 里使用（X0451）。依赖来了执行这个块，走了就撤回。`during` 只能直接写在线里，或者 `weave`、另一个 `during` 里（X0452）。

```x
/// 显示消息的地方。
interface Screen @1 {
    /// 显示一行，可以撤掉。
    /// line: 内容
    act show(line: String)
}

/// 问候。
strand Greeter @1 {
    need screen: Screen@1 optional
    var shown: Bool = false

    during screen {
        do screen.show("你好")
        set shown = true
    }

    /// 屏幕来过没有。
    tool was_shown() -> Bool {
        return shown
    }
}
```

工具里要用可选的依赖时，把它改成必需的，或者另写一根必需它的线。

## 3　可撤销的操作 `act`

`forward` 做，`backward` 撤。`forward` 返回的值会原样交给 `backward(名字)`，用来记住该撤什么。

```x
/// 编号和名字的登记表。
strand Registry @1 {
    keep names: Map[I64, String] = Map.new()
    keep next_id: I64 = 1

    /// 登记一个名字，返回编号。
    act register(name: String) -> I64 {
        forward {
            const id = next_id
            set next_id = id + 1
            names.insert(key: id, value: copy(name))
            return id
        }
        backward(id) {
            names.remove(id)
        }
    }

    /// 登记几个名字：有空的就全都不登记。
    /// list: 名字
    tool register_all(list: List[String]) -> Bool {
        trial {
            for name in list {
                require not name.is_empty()
                do register(name)
            }
        } otherwise {
            return false
        }
        return true
    }

    /// 登记了几个。
    tool count() -> I64 {
        return names.len()
    }
}
```

**`commutes`**：没写时，同一时刻只能有一根线使用这个 `act`，第二根线启动时报 X0821。几根线要一起用，接口和实现的签名后面都写 `commutes`，并且 `backward` 只撤自己那一份（减去加上的数、按编号删除），不能把旧值整个写回去。`x test` 会换一种次序撤销来检查。

普通函数没有 `backward`，临时写撤销动作，`do` 和 `undo` 后面都是普通的调用：

```x
/// 状态灯。
strand Lamp @1 {
    fn show(line: String) {
        log(line)
    }

    weave {
        do show("开") undo show("关")
    }
}
```

## 4　要么都做、要么都不做 `trial`

`trial { }` 里 `require 条件` 不成立时，块里做过的 `do` 全部撤回，字段也恢复原样，再执行 `otherwise`。例子见上一节。`require` 只能写在 `trial` 里（X0404）。

- 块里的 `?` 遇到错误，也会先撤回、恢复字段，再把错误交给调用方，不执行 `otherwise`。
- 用 `return`、`break`、`continue` 离开算做成了，做过的都留下。所以“不行就不做”写 `require` 或 `?`，不要写成 `return err(...)`（那样算做成，做过的不撤回）。
- 函数里的局部 `var` 不恢复。

## 5　等待与 `hold`

一根线同一时刻只执行一个调用，所以普通的读写不用锁。但是在**等待点**会让别的调用进来：调用依赖、`wait`、`pay`、`together`，以及调用含有这些的函数。

因此，**等待之后要重新读字段**。用等待之前读到的旧值去写，会冲掉别人的修改，编译器给警告 X0460。

```x
/// 汇率。
interface Rates @1 {
    /// 一美元换多少分。
    fn usd() -> I64
}

/// 钱包。
strand Purse @1 {
    need rates: Rates@1
    keep cents: I64 = 0

    /// 存美元，返回余额。
    tool add_usd(amount: I64) -> I64 {
        const rate = rates.usd()
        // 等待之后才读 cents，这样写是对的。
        set cents = cents + (amount * rate)
        return cents
    }

    /// 花掉一半美元，按现在的汇率算；中间不让别的调用进来。
    tool spend_half() -> I64 {
        hold {
            const before = cents
            const rate = rates.usd()
            set cents = before - ((before / 2 / rate) * rate)
        }
        return cents
    }
}
```

`hold { }` 期间别的调用都要排队。只在读、等、写必须连成一体时用，里面不要放很慢的事（例如调用大模型）。

常用的等待：`wait 5s`，可以用变量：`wait delay`，类型是 `Duration`。等一个依赖而且要限时，包一层 `uses pay` 的函数再 `pay ... within`（SKILL.md 第 6 节）。

**取消。** 用户取消、超时、换线时，等待中的调用立刻停，循环在下一圈开始前停；做过的 `do` 撤回，`fire` 过的执行补偿。所以没有等待的长循环也停得下来，不用自己检查取消。

## 6　同时做几件事 `together`

```x
/// 查价格的地方。
interface Prices @1 {
    /// 查一件东西的价格，单位是分。
    fn price(name: String) -> Result[I64, PriceErr]
}

/// 没查到的原因。
pub choice PriceErr {
    unknown
}

/// 比价。
strand Compare @1 {
    need prices: Prices@1

    /// 同时查几件东西，最多三个一起。返回的顺序和名字一样。
    /// names: 东西的名字
    tool lookup(names: List[String] len 1..=20) -> List[String] {
        return together for name in names limit 3 {
            describe(name)
        }
    }

    fn describe(name: String) -> String {
        return match prices.price(name) {
            ok(n) => "\{name}：\{n} 分"
            err(e) => "\{name}：没查到（\{e}）"
        }
    }
}
```

- 每一项只能是一个表达式，要做几步就写成函数。结果是列表，顺序不变。
- 几件不同的事：`const r = together {` 换行 `a: f()` 换行 `b: g()` 换行 `}`，再用 `r.a`、`r.b`。
- 各项不能修改字段和外面的变量（X0430）。先收集结果，等 `together` 结束再写。各项读到的字段是块开始时的值。
- `limit` 要是正数。`limit` 可以不写成字面量，运行时不是正数会断线。
- 某一项里用 `?` 传出错误，会取消其他项，已经做完的执行 `compensate`，整个块失败。想各自处理错误，就像上面那样在函数里处理完，或者不写 `?`，把 `Result` 留在结果里。

发 POST 请求、调用大模型要写 `fire`，也能同时做：把整个 `fire ... compensate ...` 写成一项。

```x
/// 大模型。
interface Model @1 {
    /// 问一句。
    fn ask(prompt: String) -> Result[String, String] uses fire
}

/// 同时问几次。
strand Asker @1 {
    need model: Model@1

    /// 每个问题各自成功或失败。
    /// questions: 要问的问题
    tool ask_all(questions: List[String] len 1..=20) -> List[Result[String, String]] uses fire {
        return together for q in questions limit 3 {
            fire model.ask(prompt: q)
                compensate none
        }
    }

    /// 正反两面都要，有一面失败就整个失败。
    /// topic: 话题
    tool both_sides(topic: String) -> Result[String, String] uses fire {
        const r = together {
            pro: fire model.ask(prompt: "说说赞成\{topic}的理由")?
                compensate none
            con: fire model.ask(prompt: "说说反对\{topic}的理由")?
                compensate none
        }
        return ok("赞成：\{r.pro}\n反对：\{r.con}")
    }
}
```

- `fire` 只能是一项的开头：不能放进括号、参数、`match` 或别的表达式。也不能带 `after quiet`（X0031）。

## 7　先看草稿再提交 `Preview`

要改动外界、又想先让人看一眼的工具，返回 `Preview[T]`：`draft` 只算结果，不能有副作用；用户同意以后宿主才执行 `apply`。

```x
/// 存文章的地方。
interface Pages @1 {
    /// 读一篇。
    fn load(name: String) -> String
    /// 换掉全文。
    fn save(name: String, body: String) uses fire
}

/// 改文章。
strand Editor @1 {
    need pages: Pages@1

    /// 在文章末尾加一段。先给用户看改完的全文，同意以后才保存。
    /// name: 哪一篇
    /// extra: 要加的内容
    tool append(name: String, extra: String) -> Preview[String] uses fire {
        draft {
            const old = pages.load(name)
            return "\{old}\n\{extra}"
        }
        apply(result) {
            fire pages.save(name: name, body: result)
                compensate none
        }
    }
}
```

要拒绝就用 `?`：`draft`、`apply` 里的 `?` 不受返回类型的限制，遇到错误时这次草稿或提交失败，原因交给用户。

测试里 `h.append(...)` 只出草稿，得到 `testing.Draft[String]`：内容是 `.value`，`.approve()` 像用户同意了那样提交（`testing.md` 第 3 节）。

## 8　换版本时迁移状态

换成新版本时，`keep` 按名字交接。字段的名字、顺序、类型都没变，就原样带过去；变了就要写 `migrate`，否则换不了。做法：把旧的记录改个名字留在源码里，线的版本号加一。

```x
/// 第 1 版的设置，只用来迁移。
record SettingsV1 {
    name: String
}

/// 设置。
record Settings {
    name: String
    volume: I64
}

/// 播放器。
strand Player @2 {
    keep settings: Settings = Settings { name: "默认", volume: 50 }

    migrate settings from SettingsV1 as old {
        return Settings { name: old.name, volume: 50 }
    }

    /// 现在的音量。
    tool volume() -> I64 {
        return settings.volume
    }
}
```

- 比较的是字段（分支）的名字、顺序和类型。只改了记录的名字，不用写 `migrate`；写了反而报 X1103。
- 不会一版一版连着迁移。要支持从第 1 版直接到第 3 版，就再写一个来源是第 1 版的 `migrate`。
- 块里只能做纯计算：不能用线的字段、工具、依赖，不能等待（X0414、X0442）。接不上就 `fail`，换线作废，退回旧版本。
- `--state` 存的数据在下次启动时按同样的规则接上。接不上，这根线不启动，存的数据原样留着。
- 存的是撤销 `act` 以后的值。`keep` 不加密，不要放 key 和密码。

最省事的办法是**只加新的 `keep`**，不改旧的：新增的 `keep` 用初值，不用写 `migrate`。不要给 `keep` 改名：名字对不上就当成新的，旧的值会丢，而且没有提醒。

## 9　和别的程序共享内存 `membrane`

别的程序（Go、C、Python、Rust）开放一块命名的共享内存，X 按偏移直接读写。字段只能是数字、`Bool`、底层是它们的区分类型，和由它们组成的记录，不能写范围限制（X0612）。

```x
/// 音频软件开放的内存。
membrane AudioApp @1 {
    from shared "demo.audio"
    /// 每次改动加一。
    field seq: U32 at 0 read
    /// 现在的响度。
    field level: F64 at 8 read
    /// 音量，0 到 1。
    field gain: F64 at 16 write
}

/// 太响就调小。
strand Limiter @1 {
    need audio: AudioApp@1

    weave {
        audio.gain <~ 0.8
    }

    /// 等下一次响度变化，返回新的响度。五秒内没有变化就是错误。
    tool next_level() -> Result[F64, OverBudget] {
        const now = audio.seq
        const changed = (wait audio.seq != now within 5s)?
        log("第 \{changed} 次")
        return ok(audio.level)
    }
}
```

- 写只能用 `<~`，并且只能写在 `weave` 和 `during` 里；线拆出时自动恢复原值。
- `at` 是字节偏移，要是类型大小的整数倍（X0613），字段不能重叠（X0614）。可以写成 `0x10`。
- `read` 的字段不能写（X0610）。`write` 的字段同一时刻只能有一根线写（X0820）；几根线各压一层时写 `write layered`，生效的是最上面一层。
- 等对方改动，等的是一个每次加一的序号字段，不要等内容本身。只有 `wait 依赖.字段 != 旧值` 这一种写法（X0615），字段不能是记录，得到新读的值；加 `within` 时得到 `Result[T, OverBudget]`。已经不一样时立刻返回。
- 对方的程序没启动时，线等着。想照常运行，写 `need audio: AudioApp@1 optional`，在 `during audio { }` 里用。
- 读一个数字是完整的，读一个记录可能一半新一半旧。每次读都会重新取，要用同一个值先存进 `const`。

## 10　等忙完再做 `after quiet`

通知、上报这类事，想等手上的调用都结束了再做：

```x
/// 上报的地方。
interface Report @1 {
    /// 报一条。
    fn post(line: String) uses fire
}

/// 小店。
strand Shop @1 {
    need report: Report@1
    keep stock: I64 = 3

    /// 卖一件，返回还剩几件。
    tool sell() -> Result[I64, String] uses fire {
        if stock == 0 {
            return err("卖完了")
        }
        fire report.post("卖了一件")
            compensate none
            after quiet
        set stock = stock - 1
        return ok(stock)
    }
}
```

- 工具先返回，这根线没有别的调用时才执行。断线、被取消时不执行。**返回 `err` 时照样执行**，所以先判断，再登记。
- 没有结果：不能写 `const r = fire ... after quiet`，也不能作 `together` 的一项（X0031）。
