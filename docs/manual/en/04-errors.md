# 4. When things go wrong

X has no null and no exceptions. Anything that may be missing or may fail says so in its type, and code that ignores it does not compile.

## `Option`: may be missing

An `Option[T]` is either `some(value)` or `none`.

```x
fn find_phone(book: Map[String, String], name: String) -> String {
    const phone = book.get(name) else {
        return "No number for \{name}"
    }
    return phone
}

fn first_or_zero(xs: List[I64]) -> I64 {
    return xs.first().unwrap_or(0)
}
```

```x 语句
var jobs = [1, 2]
const first = if const n = jobs.first() { n } else { 0 }
log("\{first}")
while const job = jobs.pop() {
    log("\{job}")
}
```

Use `if const` or `while const` to take a value out of an `Option`. Only `some` enters the branch. The name is read-only and visible only in that branch. The loop evaluates the condition again on each iteration and stops at `none`.

Other ways to handle an `Option` include the following.

- `const x = ... else { ... }` runs the block when the value is missing. The block must end by leaving, with `return`, `break`, `continue` or `fail`.
- `unwrap_or(default)` falls back to a default.
- `match` handles `some(v)` and `none` separately.
- `map(|v| ...)` changes the value if there is one, and leaves `none` alone.
- `?` makes the whole function return `none` when the value is missing. The function itself must return an `Option`.

## `Result`: may fail

A `Result[T, E]` is either `ok(result)` or `err(reason)`. The reason is usually a `choice` that lists every possible failure.

```x
use std.text

/// The age was not filled in properly.
pub choice AgeErr {
    /// Nothing entered.
    empty
    /// Not a number.
    not_number
    /// Not plausible.
    out_of_range(value: I64)
}

fn parse_age(input: String) -> Result[I64, AgeErr] {
    const s = input.trim()
    if s.is_empty() {
        return err(AgeErr.empty)
    }
    const n = text.parse_int(s) else {
        return err(AgeErr.not_number)
    }
    if n < 0 or n > 150 {
        return err(AgeErr.out_of_range(value: n))
    }
    return ok(n)
}

/// The age difference between two people.
fn gap(a: String, b: String) -> Result[I64, AgeErr] {
    const x = parse_age(a)?
    const y = parse_age(b)?
    return ok(x - y)
}

fn show(a: String, b: String) -> String {
    return match gap(a: a, b: b) {
        ok(n) => "\{n} years apart"
        err(out_of_range(v)) => "\{v} is not a plausible age"
        err(e) => "Invalid input: \{e}"
    }
}
```

**`?` is what you will use most.** On success it takes out the result. On failure the whole function returns that failure. When a function can fail in several ways, join them with `|`: `Result[I64, AgeErr | NetErr]`. If two of them have a case with the same name, write the type in the `match`: `err(AgeErr.empty)`.

To look at the reason before leaving, write `else |e|`:

```x
use std.text

fn count_or_zero(input: String) -> I64 {
    const n = text.parse_int(input) else |e| {
        log("Invalid count: \{e}")
        return 0
    }
    return n
}
```

When a function you call fails for a different kind of reason than your own, convert the reason with `map_err` before the `?`:

```x
use std.text

/// The price could not be read.
pub choice PriceErr {
    /// There is no price.
    missing
    /// It is not a number.
    bad(input: String)
}

fn price(row: Map[String, String]) -> Result[I64, PriceErr] {
    const raw = row.get("price").ok_or(PriceErr.missing)?
    const n = text.parse_int(raw).map_err(|e| PriceErr.bad(raw))?
    return ok(n)
}
```

Some details:

- In a function that returns `Result`, you cannot use `?` on an `Option`, or the other way round. `ok_or(reason)` turns an `Option` into a `Result`, and `ok()` turns a `Result` into an `Option`.
- Two ready-made errors are written by name alone. `err(OverBudget)` means [a paid action exceeded its budget](06-effects.md), and `err(RangeErr)` means a number did not fit.
- You can add a note after `?`, as in `load() ? "read the config"`, for people reading the code. It is not shown at run time today. If users should see it, define an error of your own.

A `Result` cannot be ignored. Calling a function that may fail without looking at the result is a compile error.

## `fail`: the program itself is wrong

```x
fn percent(part: I64, whole: I64) -> I64 {
    if whole <= 0 {
        fail("whole must be greater than 0, but is \{whole}")
    }
    return (part * 100) / whole
}
```

`fail` stops the entire strand. We say the strand **breaks**. All its undoable actions are rolled back, and other strands are not affected. An out-of-range list index, a division by zero and an integer overflow also break the strand. The reason names the file and line, such as `ledger.x:42`, so you know which line to fix.

Which one to use:

| Situation | Use |
|---|---|
| Not found, not filled in | `Option` |
| Network down, bad user input, insufficient funds | `Result` |
| Should be impossible, so it can only be a bug | `fail` |
