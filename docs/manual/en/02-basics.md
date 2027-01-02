# 2. Basics

The examples in this chapter are pieces of code from inside a function, unless they show whole functions.

## Variables

```x 语句
const name = "Ann"
var score = 60
set score = score + 10
log("\{name} scored \{score}")
```

- `const` never changes, `var` can. Prefer `const` whenever it works.
- Changing something requires `set`, so every modification is visible at a glance. There is no `+=` or `++`.
- `log` writes one line to the log.
- You rarely need to write types, because the compiler infers them. It cannot infer the type of an empty list or map, so write it out: `var names: List[String] = []`.

**No name may be reused.** A new name cannot match one that is already visible, and defining something you never use is an error too. These two rules catch a lot of careless mistakes.

**Naming.** Variables and functions use lowercase with underscores, such as `total_price`. Types start with a capital letter, such as `OrderItem`. Names are limited to English letters, digits and underscores. Text and comments can be in any language.

## Numbers

| Type | Used for |
|---|---|
| `I64` | Integers, the default |
| `F64` | Decimals, the default |
| `U8`, `U16`, `U32`, `U64`, `I8`, `I16`, `I32`, `F32` | When you need a specific size |

```x 语句
const width = 12
const height = 5
const area = width * height
const cost = (area * 3) + 20
const half = 7 / 2
const rest = 7 % 2
const ratio = 7.0 / 2.0
log("\{area} \{cost} \{half} \{rest} \{ratio}")
```

- Dividing two integers drops the fraction: `7 / 2` is `3`. `%` gives the remainder.
- **Mixing addition or subtraction with multiplication or division requires parentheses**: `(area * 3) + 20`. There is no precedence to remember or misread.
- Integer overflow and division by zero stop the program. You never silently get a wrong result.
- Numbers of different types cannot be combined directly. Convert them first:

```x 语句
const small: U8 = 200
const big: I64 = widen(small)
const back = narrow[U8](big + 100).unwrap_or(255)
const whole = round(3.6).unwrap_or(0)
log("\{big} \{back} \{whole}")
```

`widen` converts to a larger type, which always fits. `narrow` converts to a type that may be too small, and `unwrap_or(255)` means "use 255 if it does not fit". To turn a decimal into an integer, use `round` (to nearest), `floor`, `ceil` or `trunc`.

`F64` has a tiny error: `0.1 + 0.2` is not exactly `0.3`. For money use `std.decimal`, which is exact:

```x
use std.bigint
use std.decimal

/// Adds tax and keeps two decimals.
fn with_tax(price: decimal.Decimal) -> String {
    const rate = decimal.make(units: bigint.of(108), digits: 2)
    return price.mul(rate).fixed(2)
}
```

For integers beyond the range of `I64`, use `std.bigint`.

`widen` only goes to types that hold every value. `U8` to `I64` works, but `I64` to `F64` does not, because very large integers would lose precision. Use `narrow[F64](x)` there.

Numbers can also be written like this:

```x 语句
const million = 1_000_000
const mask = 0xff
const bits = 0b1010_0001
const tiny = 1.5e-3
log("\{million} \{mask} \{bits} \{tiny}")
```

Integers also have a few methods. Write `n.pow(3)` for a power and `n.abs()` for the absolute value. If an overflow should not stop the program, use `checked_add`, which gives an `Option`:

```x 语句
const volume = 12.pow(3)
const gap = (3 - 10).abs()
const sum = volume.checked_add(gap).unwrap_or(0)
log("\{volume} \{gap} \{sum}")
```

### Working with bits

Flags, colors and file formats need this. You can skip it for now.

```x 语句
const color: U32 = 0x3366ff
const red = (color >> 16) & 0xff
const no_blue = color & ~0xff
const both = 0b0101 | 0b0010
log("\{red} \{no_blue} \{both}")
```

- `&` is and, `|` is or, `^` is exclusive or, `~` flips every bit, `<<` shifts left and `>>` shifts right. Mixing different ones needs parentheses.
- `wrap_to[U8](x)` keeps only the low bits. When a hash should wrap around instead of stopping, use `a.wrapping_mul(b)` and `a.wrapping_add(b)`.

Durations and token counts have their own notation and types: `100ms`, `1.5s`, `30min`, `2h`, `2000tok`. You can add, subtract and compare values of the same kind, but you cannot mix them with plain numbers. Milliseconds are never mistaken for seconds.

## Text

```x 语句
const city = "Zürich"
const line = "City: \{city}, \{city.chars().len()} characters"
const poem =
    \\The fog comes
    \\on little cat feet.
log("\{line}\n\{poem}")
```

- `\{...}` puts a value into the text. You cannot write quoted text inside the braces, so store it in a `const` first.
- Text cannot be joined with `+`. Use `\{...}`. To build up text in a loop, write `set text = "\{text}\{line}\n"`. This stays fast even over tens of thousands of lines.
- `\n` is a newline, `\t` a tab, `\"` a quote, `\\` a backslash, and `\u{1F600}` a character by its code.
- Single quotes hold one character: `'x'`, of type `Char`. `chars()` gives you a list of `Char`.
- For text of several lines, start each line with `\\`. The contents are kept exactly as written.
- `len()` is the **number of bytes**. `ü` takes 2 bytes and a Chinese character takes 3. For the number of characters, use `chars().len()`.

Any value can go inside `\{...}` without converting it first:

| Value | Shown as |
|---|---|
| Decimals | `3.0`, `0.1`; whole values keep the decimal point |
| Durations | `1500ms`, `2s`, `90min`, in the largest unit that divides evenly |
| Lists, maps | `[1, 2]`, `["a", "b"]`, `{"a": 1}` |
| Records, choices | `Point { x: 1, y: 2 }`, `circle(2.0)` |
| Values that may be missing or failed | `some(5)`, `none`, `ok(1)`, `err(not_found)` |
| Bytes | `0x00ff10` |

For a fixed number of decimal places, use `text.fixed`, described in [chapter 11](11-reference.md).

Common methods: `trim()` removes surrounding whitespace, `split(",")` splits, and `contains("a")` and `starts_with("a")` test. [Chapter 11](11-reference.md) lists the rest.

## Conditions

```x 语句
const age = 20
const member = true
if age >= 18 and member {
    log("Come in")
} else if age >= 18 {
    log("Please join first")
} else {
    log("Sorry")
}
const price = if member { 80 } else { 100 }
log("\{price} dollars")
```

- Use the words `and`, `or` and `not`, not symbols. Mixing `and` with `or` requires parentheses.
- An `if` at the start of a statement runs a block of statements. Start the block on a new line.
- To choose a value, include an `else` and write one expression in each branch. You can use line breaks. All branches must produce the same type.

## Loops

```x 语句
var total = 0
for i in 1..=10 {
    if i % 2 == 0 {
        continue
    }
    set total = total + i
}
for fruit in ["apple", "pear"] {
    log(fruit)
}
while total > 5 {
    set total = total - 5
}
log("\{total}")
```

- `1..=10` includes 10, `0..10` does not.
- `break` ends the loop, `continue` skips to the next round.
- `for` works on lists, maps, integer ranges, and dependencies marked `many` ([chapter 10](10-upgrade.md)).
- You may change the list you are looping over. The loop still walks the contents it started with.

```x 语句
outer: for row in [[1, 0, 2], [3, -1]] {
    for i, value in row {
        if value < 0 {
            break outer
        }
        if value == 0 {
            continue outer
        }
        log("\{i}: \{value}")
    }
}
for i in (0..10).reversed() step 2 {
    log("\{i}")
}
```

The first loop prints `0: 1` and `0: 3`. The index starts at zero for each row. A zero skips to the next row and a negative value ends both loops. You can also label a `while` loop. Write `_` for an item you do not need.

The second loop prints 9, 7, 5, 3, 1. Reverse the range first, then take every second number. A step must be positive and have the same integer type as the bounds.

### Updating a map entry

```x 语句
var lists: Map[String, List[I64]] = Map.new()
const name = "a"
if not lists.contains(name) {
    set lists[name] = []
}
lists[name].push(3)
log("\{lists[name]}")

var counts: Map[String, I64] = Map.new()
counts.update(key: name, start: 0, f: |n| n + 1)
log("\{counts[name]}")
```

`set m[k] = v` adds or replaces an entry. Reading `m[k]` requires the key to exist. Use `m.get(k)` if it might be absent. You can change an existing value in place, as in `lists[name].push(3)`. For nested assignments, only the final key can be new. `update` applies the function to the old value or to `start` if the key is missing.

To append to a list in a map, use `m[k].push(v)`. Fetching the list, editing it and putting it back with `insert` copies the entire list each time. That gets slow as the list grows.

## Functions

Recursion depth depends on how much stack space each call uses. Each thread gets 16 MiB by default. If you see `stack overflow`, add `--stack 64m` before `--` in `x run` to raise the stack size to 64 MiB per thread.

```x
/// The price after a discount.
/// price: the original price
/// percent: how much of it to charge, so 80 means 20% off
pub fn discount(price: I64, percent: I64) -> I64 {
    return (price * percent) / 100
}

fn total(prices: List[I64]) -> I64 {
    var sum = 0
    for p in prices {
        set sum = sum + discount(price: p, percent: 80)
    }
    return sum
}

fn double(n: I64) -> I64 {
    return n * 2
}

fn demo() -> I64 {
    return double(total([100, 50]))
}
```

- **With two or more parameters, the call must name them**: `discount(price: p, percent: 80)`. You cannot swap two numbers by accident. With a single parameter the name is optional.
- `pub` makes a function available to other modules, and requires a doc comment.
- In a function that returns a value, every path must `return`.
- Parameters cannot be modified. Write `var x = parameter` first if you need to.
- There are no default parameters and no overloads.
- Functions cannot be stored in variables or passed to functions you write. `|x| ...` can only appear directly inside a list method ([chapter 3](03-data.md)).

## Comments

`//` is a comment for people reading the code. `///` is documentation. It goes above a declaration and shows up in editor hints and tool descriptions. Document a parameter with `/// name: description`.
