# 8. Testing

Tests live in files whose names end in `_test.x`, in the same directory as the code they test. Run them with `x test directory`.

Tests never touch the network and use a fake clock, so they are fast, stable and give the same result every time.

## An example

The code under test is a shop that retries a failed payment after one second.

```pack shop/x.pack
pack shop @0.1.0
```

```x shop/shop.x
/// Takes payments.
pub interface Pay @1 {
    /// Charges an amount and returns the receipt number.
    /// amount: the amount in cents
    fn charge(amount: I64) -> Result[String, PayErr] uses fire
}

/// The payment failed.
pub choice PayErr {
    /// Not enough money.
    declined
    /// No connection.
    offline
}

/// 10 dollars off orders of 100 dollars or more.
fn final_price(price: I64) -> I64 {
    if price >= 10_000 {
        return price - 1_000
    }
    return price
}

/// A shop.
strand Shop @1 {
    need cashier: Pay@1

    /// Buys an item and returns the receipt number.
    /// price: the list price in cents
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

The tests:

```x shop/shop_test.x
use std.testing
use std.time

test "discount" {
    expect final_price(9_999) == 9_999
    expect final_price(10_000) == 9_000
}

/// A fake payment service that remembers what it charged.
strand FakePay @1 {
    /// Takes payments.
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

    /// Makes the next few charges fail to connect.
    tool break_next(times: I64) {
        set failures = times
    }

    /// The amounts charged.
    tool received() -> List[I64] {
        return amounts
    }
}

test "charges the discounted price" {
    const pay_desk = weave FakePay
    const shop = weave Shop
    const r = fire shop.buy(12_000)
        compensate none
    expect r == ok("A1")
    expect pay_desk.received() == [11_000]
}

test "retries after one second when offline" {
    const pay_desk = weave FakePay
    const shop = weave Shop
    pay_desk.break_next(1)
    const start = time.monotonic()
    const r = fire shop.buy(500)
        compensate none
    expect r == ok("A1")
    expect time.monotonic() - start == 1s
}

test "does not run when the price is out of range" {
    weave FakePay
    const shop = weave Shop
    expect testing.call_json(h: shop, name: "buy", args: "{\"price\": 0}").is_err()
}
```

## Three ways to test

**Testing functions.** Call them directly and use `expect` to state what should hold. Put calculations into ordinary functions and test them this way. It is the simplest.

**Testing strands.** `weave StrandName` weaves a strand in and gives you a handle. Call its tools with `handle.tool(...)`. The interfaces it needs come from **fake strands** in the test, so weave the fakes first and then the strand under test. A fake strand is an ordinary strand. It can have tools of its own for setting the scene and checking what it received.

When its dependencies are in place, `weave` waits for the first run of the strand's `weave` block to finish. If that block waits for time to pass, the test clock moves forward. Next, any `during` blocks that can already be entered run until they finish or stop to wait for time. The clock no longer moves by itself during this step. If a `during` polls every 200 milliseconds, for example, `weave` returns when it first waits. To see the next poll, write `wait 200ms` in the test.

The standard library has ready-made fakes for common cases:

| Fake strand | Stands in for | How to set it up |
|---|---|---|
| `testing.FakeFolder` | `fs.Folder` | `put` adds a file, `content` shows one, `read_only` makes it read-only |
| `testing.FakeTerminal` | `cli.Terminal` | `type_in` prepares input, `output` and `errors` show what was written |
| `testing.FakeProgram` | `process.Program` | `answer` and `answer_failure` prepare results, `calls` shows the arguments received |
| `testing.FakeHttp` | `net.Http` | `answer` and `refuse` prepare replies by address, `slow_down` adds delay, `requests` shows what was received |
| `testing.FakeLive` | `net.Live` | `answer` replies piece by piece, `answer_bytes` does so in bytes, `answer_with` sets the status code, `break_off` disconnects midway |
| `testing.FakeSystemFolder`, `testing.FakeSystemProgram` | `system.Folder`, `system.Program` | See below |
| `testing.FakeEvents` | `system.Events` | `advance` moves time forward, `fail` makes one wait fail |

They all have a tool such as `fail_next` or `refuse` for trying out failures. There is no ready-made fake for WebSocket. [Chapter 9](09-network.md) shows how to write one.

The next strand reads a note from a folder.

```pack notes/x.pack
pack notes @0.1.0
```

```x notes/notes.x
use std.fs

/// Notes.
strand Notes @1 {
    need folder: fs.Folder@1

    /// The size of the note in bytes.
    tool size() -> Result[I64, fs.FsErr] {
        return ok(folder.read_text("about.txt")?.len())
    }
}
```

```x notes/notes_test.x
use std.fs
use std.testing

test "with and without a note" {
    const f = weave testing.FakeFolder
    const n = weave Notes
    expect n.size() == err(fs.FsErr.missing("about.txt"))
    f.put(path: "about.txt", body: "abc")
    expect n.size() == ok(3)
}
```

`Notes` sees this fake folder. To look at what it wrote, use `f.content("about.txt")`.

The dependency in `Notes` is called `folder`, the same name the fake folder provides, so they are paired directly. If the names differ, rename the fake when weaving it in. For a dependency `need docs: fs.Folder@1`, write `weave testing.FakeFolder as docs` in the test. For two folders do the same, giving each its own name.

If the dependency is `need docs: system.Folder@1`, first write `const disk = weave testing.FakeFolder as storage`, then `const docs = weave testing.FakeSystemFolder as docs`, and weave in the strand under test last. Prepare contents with `disk.put` and check results with `disk.content`. Ordinary errors of the in-memory folder are converted by `system.from_fs`, with the origin `unknown`.

To test whether the program can tell a read-only grant from a refusal by the operating system, pass the matching `system.SystemErr` to `docs.fail_next(why)`. The next read or write gets exactly that error and the files stay unchanged. Later operations reach the in-memory folder again. The test does not need access to a real directory.

To test `Version` from [chapter 12](12-files.md), use `const p = weave testing.FakeSystemProgram as app`. `p.answer(output)` prepares one program result and `p.fail_next(why)` prepares one failed call. They are delivered in the order you prepared them. `p.calls()` shows the requests actually received, which lets you check that nothing is run again by accident after a timeout. No external program is started during the test.

**Calling the way a model does.** `testing.call_json` passes parameters as JSON and checks their limits first. Use it to test that invalid parameters are rejected.

## Tools with a preview

In tests, tools that return `Preview` ([chapter 6](06-effects.md)) also work in two steps. Calling one only gives you the draft, and nothing has changed yet. `d.value` is the content of the draft, and `d.approve()` is the same as the user agreeing:

```pack todo/x.pack
pack todo @0.1.0
```

```x todo/todo.x
/// A to-do list.
strand Todo @1 {
    keep items: List[String] = []

    /// Adds an item.
    /// what: what to do
    tool add(what: String) {
        items.push(copy(what))
    }

    /// What is still to be done.
    tool left() -> List[String] {
        return items
    }

    /// Deletes items containing a word. Lists them first.
    /// word: the word to look for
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
test "deletes only after approval" {
    const todo = weave Todo
    todo.add("buy milk")
    todo.add("go running")
    todo.add("buy a book")

    const d = todo.clear("buy")
    expect d.value == ["buy milk", "buy a book"]
    expect todo.left().len() == 3

    d.approve()?
    expect todo.left() == ["go running"]
}
```

Applying can fail too, for example when `apply` cannot write a file. That is why `approve()` is followed by `?`. If it fails, the test fails and states the reason.

## Time

The clock in tests is fake. When all code is waiting, the clock jumps straight to the next moment something should wake up, so even `wait 24h` finishes at once.

## When a test fails

```text
FAIL shop/shop_test.x:40 charges the discounted price
  expect r == ok("A1")  （shop/shop_test.x:45:12）
    r = {"err": "declined"}
    ok("A1") = {"ok": "A1"}
  重跑：x test shop/shop_test.x -k "charges the discounted price"
```

You see which line did not hold, the values at that moment, and after "重跑" (rerun) the command that runs only this test.

## Undo is checked for you

A mistake in an `act`'s `backward` goes unnoticed until a plugin is removed and the data is wrong. So whenever a test uses an `act`, `x test` does one more thing after the test passes. It undoes everything and checks that the fields are back to their original values. You write nothing extra.

```pack counter/x.pack
pack counter @0.1.0
```

```x counter/counter.x
/// Counting.
pub interface Counter @1 {
    /// Adds a number.
    /// n: how much to add
    act bump(n: I64) commutes
}

/// The strand that counts.
strand Count @1 {
    /// Counting.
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

    /// The current value.
    tool now() -> I64 {
        return total
    }
}
```

```x counter/counter_test.x
test "adds twice" {
    const c = weave Count
    do c.counter.bump(2)
    do c.counter.bump(3)
    expect c.now() == 5
}
```

If `backward` said `total - n - 1`, the test would fail:

```text
FAIL counter/counter_test.x:1 adds twice
  act 撤销以后没有回到原样：counter.Count 的 total 原来是 0，撤销以后是 -2
```

This says that undoing the `act` did not restore the original state: `total` in `counter.Count` was 0, and is -2 after the undo.

For an `act` marked `commutes` that was used at least twice, `x test` also undoes in a different order. The usual mistake is to remember the old value and write it all back, which overwrites changes others made later.

Two cases go undetected and need tests of your own: fields that `backward` forgets entirely, and a strand using `do` on its own `act`.

## Snapshots of tool descriptions

When a tool's description changes, models may use it differently. Run `x test directory --update` once to save the current descriptions as snapshot files. From then on `x test` lists what changed. If the change is intended, run `--update` again.

Snapshots are stored in `_snapshots` in the module directory, named `StrandName.tools.json`. Commit them with your source.

## For scripts and CI

- Exit codes: 0 means everything passed. 1 means a test failed, could not run, or a snapshot differs. 2 means the command was wrong or the source has errors.
- If no test is selected, the exit code is also 0. Automated checks should confirm that the total is above 0.
- `--json` prints one line of JSON per test, with the totals on the last line.
- A test may run for at most 10 seconds of real time. Change that with `--timeout seconds`. Time on the fake clock does not count.

## What cannot be tested this way

Real networks, files and programs, shared memory, and replacing versions (`reweave` is always refused in tests). Put the calculations into ordinary functions and test those. Try out version changes with `xhost`, using the commands in [chapter 10](10-upgrade.md).
