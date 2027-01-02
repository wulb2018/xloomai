## X0402  Undo needs a preceding call

Attach `undo` to the `do` statement it reverses. Use an ordinary call if there is nothing to undo.

```x error X0402
fn demo() {
    log("open") undo log("removed")
}
```

```x
fn demo() {
    log("open")
}
```

## X0403  Draft or apply outside a tool

A draft is the first part of a preview tool. Put its matching apply block in the same tool.

```x error X0403
fn demo() {
    draft {
        return 1
    }
}
```

```x
/// Counter.
strand Counter @1 {
    var n: I64 = 1

    /// Reset.
    tool reset() -> Preview[I64] {
        draft {
            return n
        }
        apply(plan) {
            set n = n - plan
        }
    }
}
```

## X0404  Require outside a trial

A failed `require` abandons a trial. Use a conditional for an ordinary decision outside a trial.

```x error X0404
fn demo() {
    require true
}
```

```x
fn demo() {
    if true {
        log("ready")
    }
}
```

## X0405  Reversible write needs a location

The left side of `<~` must name a location. Use a writable membrane field rather than the result of a call.

```x error X0405
fn demo() {
    demo() <~ 1
}
```

```x
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 0 write
}

/// Example.
strand Demo @1 {
    need m: Meter@1
    weave {
        m.n <~ 1
    }
}
```

## X0406  Unpaired preview blocks

Write one draft and one apply block per preview tool. The apply block receives the draft selected for approval.

```x error X0406
/// Example.
strand Demo @1 {
    /// Run the example.
    tool run() {
        apply(plan) {
            log(plan)
        }
    }
}
```

```x
/// Counter.
strand Counter @1 {
    var n: I64 = 1

    /// Reset.
    tool reset() -> Preview[I64] {
        draft {
            return n
        }
        apply(plan) {
            set n = n - plan
        }
    }
}
```

## X0407  Preview result and tool body disagree

A tool with draft and apply blocks returns `Preview[T]`. Use the type of the draft result for `T`.

```x error X0407
/// Counter.
strand Counter @1 {
    var n: I64 = 1

    /// Reset.
    tool reset() -> I64 {
        draft {
            return n
        }
        apply(plan) {
            set n = n - plan
        }
    }
}
```

```x
/// Counter.
strand Counter @1 {
    var n: I64 = 1

    /// Reset.
    tool reset() -> Preview[I64] {
        draft {
            return n
        }
        apply(plan) {
            set n = n - plan
        }
    }
}
```

## X0408  Repeated weave block

Each strand has a single weave block. Combine its setup operations in execution order.

```x error X0408
/// Example.
strand Demo @1 {
    weave {
        log("one")
    }
    weave {
        log("two")
    }
}
```

```x
/// Example.
strand Demo @1 {
    weave {
        log("one")
        log("two")
    }
}
```

## X0409  Tool value cannot travel as JSON

A tool needs an unambiguous JSON representation. Nested optional values can both encode as null, so use a single optional layer. Expose a public representation instead of passing a record with private fields, even inside a list.

```x error X0409
/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> Option[Option[I64]] {
        return none
    }
}
```

```x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> Option[I64] {
        return none
    }
}
```

## X0410  Missing compensation

A `fire` call must state how to compensate for its effect. Use `compensate none` only when no recovery action is appropriate.

```x error X0410
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() uses fire {
        fire out.send("ok")
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() uses fire {
        fire out.send("ok")
            compensate none
    }
}
```

## X0411  A fire call needs the right effect

A call to a function declaring `uses fire` needs the `fire` marker. Supply its compensation as part of the call.

```x error X0411
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() uses fire {
        out.send("ok")
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() uses fire {
        fire out.send("ok")
            compensate none
    }
}
```

## X0412  Migration target is not retained

A migration converts a retained field. Declare that field with `keep` and check the target name.

```x error X0412
/// Example.
strand Demo @1 {
    var total: I64 = 0
    migrate total from I32 as old {
        return widen[I64](old)
    }
}
```

```x
/// Example.
strand Demo @1 {
    keep total: I64 = 0
    migrate total from I32 as old {
        return widen[I64](old)
    }
}
```

## X0413  Migration repeats a type

A migration needs a distinct old type. A field that already has the current type transfers directly.

```x error X0413
/// Example.
strand Demo @1 {
    keep total: I64 = 0
    migrate total from I64 as old {
        return old
    }
}
```

```x
/// Example.
strand Demo @1 {
    keep total: I64 = 0
    migrate total from I32 as old {
        return widen[I64](old)
    }
}
```

## X0414  Migration reads live state

Compute the replacement from the old value. Live fields and dependencies are unavailable while state is transferred.

```x error X0414
/// Example.
strand Demo @1 {
    keep total: I64 = 0
    migrate total from I32 as old {
        return widen[I64](old) + total
    }
}
```

```x
/// Example.
strand Demo @1 {
    keep total: I64 = 0
    migrate total from I32 as old {
        return widen[I64](old)
    }
}
```

## X0420  A paid call needs a budget

Specify a budget after the call with `within`. A duration limits how long the operation may take.

```x error X0420
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn ask() -> Result[I64, Busy] uses pay
}

choice Busy {
    later
}

/// Example.
strand Demo @1 {
    need model: Counter@1
    /// Run the example.
    tool read() -> Result[I64, Busy | OverBudget] uses pay {
        return pay model.ask()
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn ask() -> Result[I64, Busy] uses pay
}

choice Busy {
    later
}

/// Example.
strand Demo @1 {
    need model: Counter@1
    /// Run the example.
    tool read() -> Result[I64, Busy | OverBudget] uses pay {
        return pay model.ask() within 2s
    }
}
```

## X0421  Paid call needs pay

Calling a function marked `uses pay` requires a budgeted call. Mark the invocation with `pay` and handle the budget error.

```x error X0421
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn ask() -> Result[I64, Busy] uses pay
}

choice Busy {
    later
}

/// Example.
strand Demo @1 {
    need model: Counter@1
    /// Run the example.
    tool read() -> Result[I64, Busy] uses pay {
        return model.ask()
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn ask() -> Result[I64, Busy] uses pay
}

choice Busy {
    later
}

/// Example.
strand Demo @1 {
    need model: Counter@1
    /// Run the example.
    tool read() -> Result[I64, Busy | OverBudget] uses pay {
        return pay model.ask() within 2s
    }
}
```

## X0422  Invalid budget unit

Write a time or token quantity after `within`. A plain integer does not identify the unit.

```x error X0422
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn ask() -> Result[I64, Busy] uses pay
}

choice Busy {
    later
}

/// Example.
strand Demo @1 {
    need model: Counter@1
    /// Run the example.
    tool read() -> Result[I64, Busy | OverBudget] uses pay {
        return pay model.ask() within 2
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn ask() -> Result[I64, Busy] uses pay
}

choice Busy {
    later
}

/// Example.
strand Demo @1 {
    need model: Counter@1
    /// Run the example.
    tool read() -> Result[I64, Busy | OverBudget] uses pay {
        return pay model.ask() within 2s
    }
}
```

## X0430  Parallel branch changes shared state

Each branch must leave outside variables unchanged. Here `add(x)` changes `total`. A running total depends on the previous item, so process the list in order.

```x error X0430
/// Example.
strand Demo @1 {
    var total: I64 = 0
    fn add(x: I64) -> I64 {
        set total = total + x
        return total
    }
    fn get(xs: List[I64]) -> List[I64] {
        return together for x in xs limit 2 {
            add(x)
        }
    }
}
```

```x
/// Example.
strand Demo @1 {
    var total: I64 = 0
    fn add(x: I64) -> I64 {
        set total = total + x
        return total
    }
    fn get(xs: List[I64]) -> List[I64] {
        var sums: List[I64] = []
        for x in xs {
            sums.push(add(x))
        }
        return sums
    }
}
```

## X0431  Repeated parallel result name

Give each entry in `together` a different name. The names identify the fields of the combined result.

```x error X0431
fn demo() {
    const p = together {
        a: 1
        a: 2
    }
    log("\{p.a}")
}
```

```x
fn demo() {
    const p = together {
        a: 1
        b: 2
    }
    log("\{p.a}")
}
```

## X0432  Parallel limit must be positive

A parallel loop needs room for at least one active branch. Write a positive integer for the limit.

```x error X0432
fn get(xs: List[I64]) -> List[I64] {
    return together for x in xs limit 0 {
        x + 1
    }
}
```

```x
fn get(xs: List[I64]) -> List[I64] {
    return together for x in xs limit 2 {
        x + 1
    }
}
```

## X0440  Action call needs do

Invoke an action with `do` so its reversal is recorded. Use an ordinary call for a regular function.

```x error X0440
/// Counter.
interface Counter @1 {
    /// Read the counter.
    act clear()
}

/// Example.
strand Demo @1 {
    need c: Counter@1
    weave {
        c.clear()
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    act clear()
}

/// Example.
strand Demo @1 {
    need c: Counter@1
    weave {
        do c.clear()
    }
}
```

## X0441  Missing effect declaration

Declare the effects a tool can perform. Include `uses fire` when its body sends a message with `fire`.

```x error X0441
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() {
        fire out.send("ok")
            compensate none
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() uses fire {
        fire out.send("ok")
            compensate none
    }
}
```

## X0442  Effect in a restricted context

The weave block cannot send an irreversible request. Move that request into a tool with the matching effect declaration.

```x error X0442
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    weave {
        fire out.send("ok")
            compensate none
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn send(msg: String) uses fire
}

/// Example.
strand Demo @1 {
    need out: Counter@1
    /// Run the example.
    tool send_now() uses fire {
        fire out.send("ok")
            compensate none
    }
}
```

## X0443  Interface requests a switch

The strand managing its configuration owns the switch. Keep `uses reweave` on its own tool and expose a regular interface operation.

```x error X0443
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64 uses reweave
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}
```

## X0444  Replacement needs an optional interface

A managed dependency must tolerate a gap in service during replacement. Declare it as optional and use it inside `during`.

```x error X0444
use std.upgrade

/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1
    /// Run the example.
    tool install(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            replace c with path
        }
    }
}
```

```x
use std.upgrade

/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 optional
    /// Run the example.
    tool install(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            replace c with path
        }
    }
}
```

## X0450  Provider does not implement the interface

A strand offering an interface must implement each member with its declared signature. Supply the missing method before providing the key.

```x error X0450
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    /// Counter.
    give c: Counter@1
    weave {
        provide c = self
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    /// Counter.
    give c: Counter@1
    fn read() -> I64 {
        return 0
    }
    weave {
        provide c = self
    }
}
```

## X0451  Optional dependency used outside its lifetime

A provider for an optional key can disappear. Put the access in a `during` block for that key.

```x error X0451
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 optional
    weave {
        log("\{c.read()}")
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 optional
    during c {
        log("\{c.read()}")
    }
}
```

## X0452  Misplaced or duplicate during block

Declare a dependency lifetime directly on a strand or in an allowed setup block. A tool cannot install a new lifetime handler.

```x error X0452
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 optional
    /// Run the example.
    tool run() {
        during c {
            log("\{c.read()}")
        }
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 optional
    during c {
        log("\{c.read()}")
    }
}
```

## X0453  Dependency handle used as data

A dependency key gives access to operations. Save the result of a method call instead of the handle.

```x error X0453
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1
    weave {
        const value = c
        log("\{value}")
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1
    weave {
        log("\{c.read()}")
    }
}
```

## X0454  Interface method has type parameters

An interface needs a fixed signature for each operation. Choose the concrete type that crosses the boundary.

```x error X0454
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read[T]() -> T
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}
```

## X0455  Many providers used as one

A `many` key stands for a collection of providers. Loop over the key and call each provider separately.

```x error X0455
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 many
    weave {
        log("\{c.read()}")
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@1 many
    weave {
        for item in c {
            log("\{item.read()}")
        }
    }
}
```

## X0460  State may change while waiting

Another call can change the strand field during a wait. This warning flags a write based on an older read. Read the current value after waiting.

```x error X0460
/// Example.
strand Demo @1 {
    var n: I64 = 0
    /// Run the example.
    tool run() {
        const old = n
        wait 1ms
        set n = old + 1
    }
}
```

```x
/// Example.
strand Demo @1 {
    var n: I64 = 0
    /// Run the example.
    tool run() {
        wait 1ms
        const old = n
        set n = old + 1
    }
}
```
