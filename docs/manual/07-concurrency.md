# 7　等待和同时进行

## 等待时会让别人进来

一根线同一时刻只执行一个调用。但是遇到**等待**，它会先放下手里的事，让别的调用进来，等到了再接着做。会等待的有：调用别的线、`wait`、`pay`、`together`。

所以同样的代码，放在等待之前和之后，看到的状态可能不一样：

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
    /// amount: 多少美元
    tool add_usd(amount: I64) -> I64 {
        const rate = rates.usd()
        set cents = cents + (amount * rate)
        return cents
    }
}
```

这里先等汇率，再读 `cents`，是对的。如果写成先读余额、再等汇率、最后写回去，等待期间别人存的钱就会被冲掉。编译器发现这种写法会给警告 X0460。

**记住一条就够：等待之后，重新读状态。**

实在要把几步连在一起，用 `hold { ... }`，期间别的调用都排队：

```x
/// 库存服务。
interface Stock @1 {
    /// 还有没有货。
    fn available(item: String) -> Bool
}

/// 订单。
strand Orders @1 {
    need stock: Stock@1
    keep orders: List[String] = []

    /// 最多接三单。接下了返回真。
    /// item: 要买什么
    tool place(item: String) -> Bool {
        hold {
            if orders.len() >= 3 {
                return false
            }
            if not stock.available(item) {
                return false
            }
            orders.push(copy(item))
        }
        return true
    }
}
```

`hold` 里不要放很慢的事，例如调用大模型，否则别的调用要一直等。

## 等一段时间

```x
/// 倒计时。
strand Countdown @1 {
    var left: I64 = 0

    /// 开始倒数，数完才返回。
    /// seconds: 从几开始
    tool start(seconds: I64 in 1..=3600) {
        set left = seconds
        while left > 0 {
            wait 1s
            set left = left - 1
        }
    }

    /// 还剩几秒。
    tool remaining() -> I64 {
        return left
    }
}
```

`start` 等待的时候，照样可以调用 `remaining` 看还剩几秒。

要给一件事加时限，用 `pay ... within 3s`，见[第 6 章](06-effects.md)。

**停得下来。** 用户取消、超过时限、要换新版本时，正在等待的调用马上停；正在算的，到循环的下一圈停。所以写错的死循环只毁掉那一次调用，不会把整个程序卡死。停下以前做过的 `do` 会撤回。

## 同时做几件事：`together`

```x
/// 查价格。
interface Prices @1 {
    /// 一件东西的价格，单位是分。
    fn price(name: String) -> I64
    /// 运费，单位是分。
    fn shipping(city: String) -> I64
}

/// 报价。
strand Quote @1 {
    need prices: Prices@1

    /// 一件东西送到一个城市要多少钱。
    tool total(name: String, city: String) -> I64 {
        const r = together {
            goods: prices.price(name)
            freight: prices.shipping(city)
        }
        return r.goods + r.freight
    }

    /// 查很多件，最多四件一起查。结果的顺序和名字一样。
    tool many(names: List[String]) -> List[I64] {
        return together for name in names limit 4 {
            prices.price(name)
        }
    }
}
```

- 各项同时开始，全部做完才往下走。两件各要一秒的事，一共只要一秒。
- 各项里不能修改状态。要记下结果，等 `together` 做完以后再改。各项里读到的状态，是开始那一刻的。
- 每一项是一个式子。要做几步，就写成一个函数。

撤不回的操作也能同时做，例如一次问几个大模型：把 `fire ... compensate ...` 写成一项就行，它的值是操作的结果。

```x
/// 大模型。
interface Model @1 {
    /// 问一句。
    fn ask(prompt: String) -> Result[String, String] uses fire
}

/// 问答。
strand Asker @1 {
    need model: Model@1

    /// 同时问几个问题，最多三个一起。有的成功、有的失败，分别放在结果里。
    tool ask_all(questions: List[String]) -> List[Result[String, String]] uses fire {
        return together for q in questions limit 3 {
            fire model.ask(prompt: q)
                compensate none
        }
    }

    /// 同时要正反两面的看法，缺一面都不行。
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

两种写法差一个 `?`：

- **不写 `?`**：一项失败不影响别的项，失败的原因放在结果里，由你处理。
- **写了 `?`**：一项失败，别的项马上取消，已经做完的执行 `compensate` 里的补救，然后整个工具返回这个错误。

## 常驻任务

要一直运行的事，写成一个不返回的工具，让宿主启动时就运行它：

```x
/// 心跳。
strand Heartbeat @1 {
    var beats: I64 = 0

    /// 每分钟记一次。由宿主启动。
    tool serve() {
        while true {
            set beats = beats + 1
            wait 1min
        }
    }

    /// 记了几次。
    tool count() -> I64 {
        return beats
    }
}
```

```powershell
x run app --keep-tool serve
```

`--keep-tool` 让这个工具常驻：线暂停、换了新版本以后，会自动重新运行它，程序也一直开着。
