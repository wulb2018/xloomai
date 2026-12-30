# 7. Waiting and doing things at once

## Waiting lets others in

A strand runs one call at a time. But when a call has to **wait**, the strand puts it aside, lets other calls in, and continues once the wait is over. These wait: calling another strand, `wait`, `pay` and `together`.

So the same code can see different state before and after a wait:

```x
/// Exchange rates.
interface Rates @1 {
    /// How many cents one euro is worth.
    fn eur() -> I64
}

/// A wallet.
strand Purse @1 {
    need rates: Rates@1
    keep cents: I64 = 0

    /// Deposits euros and returns the balance.
    /// amount: how many euros
    tool add_eur(amount: I64) -> I64 {
        const rate = rates.eur()
        set cents = cents + (amount * rate)
        return cents
    }
}
```

This waits for the rate first and reads `cents` afterwards, which is correct. If it read the balance, then waited for the rate, then wrote the balance back, money deposited during the wait would be lost. The compiler warns about that pattern with X0460.

**One rule is enough: after waiting, read the state again.**

If several steps really must stay together, use `hold { ... }`. Other calls queue up meanwhile:

```x
/// The stock service.
interface Stock @1 {
    /// Whether an item is in stock.
    fn available(item: String) -> Bool
}

/// Orders.
strand Orders @1 {
    need stock: Stock@1
    keep orders: List[String] = []

    /// Takes at most three orders. Returns true if this one was accepted.
    /// item: what to buy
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

Do not put slow work such as a model call inside `hold`, or every other call has to wait for it.

## Waiting for a while

```x
/// A countdown.
strand Countdown @1 {
    var left: I64 = 0

    /// Starts counting and returns when it reaches zero.
    /// seconds: where to start
    tool start(seconds: I64 in 1..=3600) {
        set left = seconds
        while left > 0 {
            wait 1s
            set left = left - 1
        }
    }

    /// Seconds left.
    tool remaining() -> I64 {
        return left
    }
}
```

While `start` is waiting, you can still call `remaining` to see how many seconds are left.

To limit how long something may take, use `pay ... within 3s`, described in [chapter 6](06-effects.md).

**It can always be stopped.** When the user cancels, a time limit passes or a new version takes over, a waiting call stops at once, and a computing one stops at the next round of its loop. An accidental infinite loop ruins only that one call and never hangs the program. Whatever the call did with `do` is undone.

## Several things at once: `together`

```x
/// Looks up prices.
interface Prices @1 {
    /// The price of an item, in cents.
    fn price(name: String) -> I64
    /// The shipping cost, in cents.
    fn shipping(city: String) -> I64
}

/// Quotes prices.
strand Quote @1 {
    need prices: Prices@1

    /// What an item costs, delivered to a city.
    tool total(name: String, city: String) -> I64 {
        const r = together {
            goods: prices.price(name)
            freight: prices.shipping(city)
        }
        return r.goods + r.freight
    }

    /// Looks up many items, at most four at a time. Results are in the order of the names.
    tool many(names: List[String]) -> List[I64] {
        return together for name in names limit 4 {
            prices.price(name)
        }
    }
}
```

- All items start together, and execution continues when all are done. Two things that take a second each take one second in total.
- Items cannot modify state. Record the results after `together` finishes. The state they read is the state at the moment they started.
- Each item is one expression. If it needs several steps, write a function.

Irreversible actions can run together too, for example to ask several models at once. Write `fire ... compensate ...` as an item. Its value is the result of the action.

```x
/// A language model.
interface Model @1 {
    /// Asks something.
    fn ask(prompt: String) -> Result[String, String] uses fire
}

/// Questions and answers.
strand Asker @1 {
    need model: Model@1

    /// Asks several questions, at most three at once. Each success or failure is in the result.
    tool ask_all(questions: List[String]) -> List[Result[String, String]] uses fire {
        return together for q in questions limit 3 {
            fire model.ask(prompt: q)
                compensate none
        }
    }

    /// Asks for both sides of a topic. Both are required.
    tool both_sides(topic: String) -> Result[String, String] uses fire {
        const r = together {
            pro: fire model.ask(prompt: "Give reasons for \{topic}")?
                compensate none
            con: fire model.ask(prompt: "Give reasons against \{topic}")?
                compensate none
        }
        return ok("For: \{r.pro}\nAgainst: \{r.con}")
    }
}
```

The two forms differ by one `?`:

- **Without `?`**, one failure does not affect the others. The reason is in the result, and you deal with it.
- **With `?`**, one failure cancels the others at once, items that already finished run their `compensate` remedy, and the whole tool returns the error.

## Long-running tools

For something that runs all the time, write a tool that never returns and have the host run it at startup:

```x
/// A heartbeat.
strand Heartbeat @1 {
    var beats: I64 = 0

    /// Counts once a minute. Started by the host.
    tool serve() {
        while true {
            set beats = beats + 1
            wait 1min
        }
    }

    /// How many beats so far.
    tool count() -> I64 {
        return beats
    }
}
```

```powershell
x run app --keep-tool serve
```

`--keep-tool` keeps the tool running. It is started again after the strand pauses or gets a new version, and the program stays open.
