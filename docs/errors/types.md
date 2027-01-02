## X0301  Mixed operators need parentheses

Group different arithmetic operations explicitly. Parentheses tell the reader which part to evaluate first.

```x error X0301
fn get() -> I64 {
    return 2 + 3 * 4
}
```

```x
fn get() -> I64 {
    return 2 + (3 * 4)
}
```

## X0302  Comparisons cannot be chained

Each comparison produces a Boolean. Join two separate comparisons with `and` to check an interval.

```x error X0302
fn get(x: I64) -> Bool {
    return 0 < x < 10
}
```

```x
fn get(x: I64) -> Bool {
    return (0 < x) and (x < 10)
}
```

## X0310  Match leaves a case open

Handle every possible input. Add the missing case, or use `_` when all remaining inputs have the same result.

```x error X0310
fn get(x: Bool) -> I64 {
    return match x {
        true => 1
    }
}
```

```x
fn get(x: Bool) -> I64 {
    return match x {
        true => 1
        false => 0
    }
}
```

## X0311  Pattern does not fit the value

Patterns must describe values of the type being matched. A Boolean needs Boolean patterns.

```x error X0311
fn get(x: Bool) -> I64 {
    return match x {
        1 => 1
        _ => 0
    }
}
```

```x
fn get(x: Bool) -> I64 {
    return match x {
        true => 1
        false => 0
    }
}
```

## X0312  An earlier arm already handles this case

The first matching arm wins. This warning means an earlier pattern covers every value the later arm could accept.

```x error X0312
fn get(x: Bool) -> I64 {
    return match x {
        _ => 0
        true => 1
    }
}
```

```x
fn get(x: Bool) -> I64 {
    return match x {
        true => 1
        false => 0
    }
}
```

## X0313  Alternatives bind different names

Each alternative joined with `|` must bind the same names with the same types. Split the arm if one case has no value to bind. Here `none` supplies no `n`.

```x error X0313
fn get(x: Option[I64]) -> I64 {
    return match x {
        some(n) | none => n
    }
}
```

```x
fn get(x: Option[I64]) -> I64 {
    return match x {
        some(n) => n
        none => 0
    }
}
```

## X0314  Pattern skips fields or matches an empty range

An interval pattern must contain at least one value. Check the order of the endpoints and whether the last one is included.

```x error X0314
fn get(x: I64) -> I64 {
    return match x {
        3..3 => 1
        _ => 0
    }
}
```

```x
fn get(x: I64) -> I64 {
    return match x {
        3..=3 => 1
        _ => 0
    }
}
```

A record pattern must cover every field. Add `..` to ignore the remaining fields. Here only `x` is needed, so the second pattern skips `y` explicitly.

```x error X0314
record Point {
    x: I64
    y: I64
}

fn horizontal(p: Point) -> I64 {
    const Point { x } = p
    return x
}
```

```x
record Point {
    x: I64
    y: I64
}

fn horizontal(p: Point) -> I64 {
    const Point { x, .. } = p
    return x
}
```

## X0320  The types do not match

Use a value of the declared type. X does not convert a string of digits to a number automatically. Remove the quotes if you meant to write a numeric literal.

```x error X0320
const port: U16 = "8080"
```

```x
const port: U16 = 8080
```

## X0321  Number does not fit the type

A literal must fit the target type. Choose a wider integer for a value above 255 when the target is `U8`.

```x error X0321
const count: U8 = 256
```

```x
const count: U16 = 256
```

## X0322  Operator does not support these values

An operator accepts specific types. Use Boolean operators to combine conditions. A record or choice needs orderable fields to support ordering. Use `a.compare(b) < 0` for BigInt or Decimal.

```x error X0322
fn get() -> Bool {
    return true + false
}
```

```x
fn get() -> Bool {
    return true or false
}
```

## X0323  Type information is missing

The compiler needs enough information to infer a type. An empty list has no first item to supply it.

```x error X0323
const ids = []
```

```x
const ids: List[I64] = []
```

## X0324  Range used as a value

Use a range in the header of a loop. To keep its values, collect them in a list.

```x error X0324
fn demo() {
    const xs = 0..5
    log("\{xs}")
}
```

```x
fn demo() {
    var xs: List[I64] = []
    for i in 0..5 {
        xs.push(i)
    }
    log("\{xs}")
}
```

## X0325  Invalid type expression

Supply the type arguments required by the type. A list takes one item type.

```x error X0325
record Box {
    values: List[I64, String]
}
```

```x
record Box {
    values: List[I64]
}
```

## X0326  No finite value can be built

A Box with a required child needs another Box before you can make the first one. Use an optional child so the last Box can hold `none`, a list that can be empty, or a choice with a base case. Recursive distinct types need a record or choice to give the cycle a finite layout.

```x error X0326
record Box {
    child: Box
}
```

```x
record Box {
    child: Option[Box]
}
```

## X0327  A constant or default depends on itself

Constant expressions must have a starting value. Break a dependency cycle by supplying one actual value.

```x error X0327
const a = b
const b = a
```

```x
const a = b
const b = 3
```

## X0328  Invalid range or length constraint

A constraint must leave at least one legal value. Check the endpoints and apply numeric ranges only to numeric types.

```x error X0328
record Box {
    n: I64 in 5..=1
}
```

```x
record Box {
    n: I64 in 1..=5
}
```

## X0329  An expanded type or value is too large

The compiler limits nesting and the size of expanded types and constants. Flatten deeply nested containers or replace repeated expressions with a computed result.

```x error X0329
record Box {
    n: List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[List[I64]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]]
}
```

```x
record Box {
    n: List[I64]
}
```

## X0330  Unknown field or method

Look up the members on the type of the value before the dot. Correct a spelling mistake or use a member declared by that type. For a missing map key, use `m.get(k).unwrap_or(default)`. The expression `m[k]` already returns the value. A generated `Color.all()` needs a non-generic choice with no data on any case.

```x error X0330
record Box {
    n: I64
}

fn get(b: Box) -> I64 {
    return b.count
}
```

```x
record Box {
    n: I64
}

fn get(b: Box) -> I64 {
    return b.n
}
```

## X0331  Value cannot be called

Parentheses invoke a function or method. Read a numeric parameter directly. To list the cases of a simple choice, call `Color.all()` with parentheses. A case declared as `all` takes precedence. A map subscript takes exactly one key.

```x error X0331
fn get(n: I64) -> I64 {
    return n()
}
```

```x
fn get(n: I64) -> I64 {
    return n
}
```

## X0332  Field used before initialization

A strand sets each field in declaration order. An initializer and the functions it calls can only use earlier fields. Move the field you need above the one that uses it, or set the dependent value in `weave`.

```x error X0332
/// Counts.
strand Counts @1 {
    var total: I64 = start
    var start: I64 = 3
}
```

```x
/// Counts.
strand Counts @1 {
    var start: I64 = 3
    var total: I64 = start
}
```

## X0340  A path returns no value

Every path through a function with a result must return a value or leave by another supported exit. Supply a fallback after a conditional return.

```x error X0340
fn read(ok_flag: Bool) -> I64 {
    if ok_flag {
        return 1
    }
}
```

```x
fn get(ok_flag: Bool) -> I64 {
    return if ok_flag { 1 } else { 0 }
}
```

## X0341  The fallback must leave the current path

A failed extraction leaves the bound name without a value. End the `else` block with a return or another control transfer.

```x error X0341
fn read(x: Option[I64]) -> I64 {
    const n = x else {
        log("empty")
    }
    return n
}
```

```x
fn read(x: Option[I64]) -> I64 {
    const n = x else {
        return 0
    }
    return n
}
```

## X0342  No matching loop

Use `break` and `continue` inside a loop. A label must refer to an enclosing loop.

```x error X0342
fn demo() {
    break
}
```

```x
fn demo() {
    return
}
```

## X0350  The error type cannot be forwarded

The error carried by `?` must be accepted by the enclosing function. Include that type in its result or handle it locally.

```x error X0350
fn get(x: Result[I64, String]) -> Result[I64, I64] {
    return ok(x?)
}
```

```x
fn get(x: Result[I64, String]) -> Result[I64, String] {
    return ok(x?)
}
```

## X0351  There is no result to unwrap

Use `?` or a fallback binding on an `Option` or a `Result`. Read an ordinary number directly.

```x error X0351
fn get(x: I64) -> I64 {
    return x?
}
```

```x
fn get(x: I64) -> I64 {
    return x
}
```

## X0352  The caller cannot receive this failure

The return type must be able to carry what `?` sends back. For `none`, `?` would return `none` early, but `I64` cannot represent it. Use zero only if that is a meaningful fallback.

```x error X0352
fn get(x: Option[I64]) -> I64 {
    return x?
}
```

```x
fn get(x: Option[I64]) -> I64 {
    return x.unwrap_or(0)
}
```

## X0353  Result left unhandled

A call returning a `Result` can fail. Handle both cases or return the result to the caller.

```x error X0353
fn read() -> Result[I64, String] {
    return ok(1)
}

fn demo() {
    read()
}
```

```x
fn read() -> Result[I64, String] {
    return ok(1)
}

fn demo() -> Result[I64, String] {
    return read()
}
```

## X0360  Type argument lacks a required capability

A type passed to a generic function must satisfy the declared constraint. Use a sortable key for an `Order` constraint. If a field prevents sorting, select a key with `items.sorted_by(|x| x.name)`. A record with a private field cannot be encoded or decoded as JSON.

```x error X0360
fn less[T: Order](a: T, b: T) -> Bool {
    return a < b
}

fn get(m: Map[String, I64]) -> Bool {
    return less(a: m, b: m)
}
```

```x
fn less[T: Order](a: T, b: T) -> Bool {
    return a < b
}

fn get(m: I64) -> Bool {
    return less(a: m, b: m)
}
```
