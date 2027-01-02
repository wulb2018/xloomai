# 3. Data

## Records: several values together

```x
/// A book.
pub record Book {
    /// The title.
    title: String
    /// The price in cents.
    price: I64
    /// The publisher, if known.
    publisher: Option[String]
}

/// Applies a discount.
/// percent: how much of the price to charge, so 80 means 20% off
pub fn (var b: Book) discount(percent: I64) {
    set b.price = (b.price * percent) / 100
}

/// Shows the book on one line.
pub fn (b: Book) line() -> String {
    const dollars = b.price / 100
    return "\{b.title}, \{dollars} dollars"
}

fn demo() -> String {
    var b = Book { title: "Walden", price: 4500, publisher: none }
    b.discount(80)
    return b.line()
}
```

- Supply each field that has no default. Use `none` for an unknown optional value (see [chapter 4](04-errors.md)).
- `fn (b: Book) line()` adds a method to `Book`, called as `b.line()`. A method that modifies the record takes `(var b: Book)`.
- Assigning a record to another variable gives you a separate copy. Changing one does not affect the other.

### Defaults, updates and unpacking

```x
record Style {
    color: String = "black"
    width: F64 = 1.0
    name: String
}

fn label() -> String {
    const a = Style { name: "axis" }
    const b = Style { width: 2.0, ..a }
    const Style { color, width: w, .. } = b
    return "\{color} \{w}"
}
```

`a` uses both defaults. `b` changes the width and leaves `a` intact. The last `const` binds the color to `color` and the width to `w`. The final `..` ignores the remaining fields.

- Defaults follow the rules for top-level constants and run each time you create a record. A field whose type uses a type parameter can only default to `none`, `[]` or `Map.new()`.
- Put `..a` last. It must have the same type and type arguments. X evaluates `a` first, then the explicit fields in declaration order. All other fields come from `a`.
- Unpack with `const` in a function body. You can nest records and ignore a field with `_`. Use `match` to test for a specific value.
- `json.decode` and `json.decode_strict` use defaults for missing fields. An explicit `null` is a value and must fit the field type. Agents passing a record to a tool still need to supply fields with defaults.

### Private fields and sorting

```x
record Account {
    name: String
    private balance: I64 = 0
}

choice Level {
    low
    middle
    high
}

fn levels() -> List[Level] {
    return Level.all().reversed().sorted()
}
```

Only the declaring module can read or write a `private` field. Other modules must obtain the record from a function. They cannot construct or update it with `..old`, but can use `Account { name, .. }` to read public fields. `private: Bool` simply names a field `private`. Interpolation still prints all fields. Treat privacy as protection against accidental changes. These records cannot be used with JSON, tool parameters or results, or remote interfaces.

`Level.all()` returns a fresh list in declaration order. This works only for choices without type parameters or case data. A case named `all` takes precedence.

If every part supports ordering, records compare fields in declaration order. Choices compare case positions first, then data. Lists and byte strings compare from the start. A shorter prefix comes first. `false` precedes `true` and `none` precedes `some`. Inside a composite value, NaNs sort last and tie with each other. Use `a.compare(b) < 0` for big integers and decimals.

## Choices: one of several cases

```x
/// How a customer pays.
pub choice Payment {
    /// Cash.
    cash
    /// A bank card.
    card(last4: String)
    /// Monthly installments.
    installment(months: I64, monthly: I64)
}

fn describe(p: Payment) -> String {
    return match p {
        cash => "cash"
        card(last4) => "card ending in \{last4}"
        installment(months, monthly) => "\{months} payments of \{monthly} cents"
    }
}

fn demo() -> String {
    const a = Payment.cash
    const b = Payment.installment(months: 3, monthly: 2000)
    return "\{describe(a)}; \{describe(b)}"
}
```

Each case can carry its own data. Write `Payment.cash` to create one, and just `cash` inside `match`.

## `match`: handling each case

`match` must handle every case. Leaving one out is an error. If you add a case to `Payment` later, the compiler points at every place that needs updating.

```x
fn size_name(n: I64) -> String {
    return match n {
        0 => "none"
        1 => "one"
        _ => "many"
    }
}

fn report(n: Option[I64]) {
    match n {
        some(v) => {
            log("There is a value")
            log("It is \{v}")
        }
        none => {}
    }
}
```

- `_` stands for all remaining cases.
- You can match integers, text, characters and `true`/`false`, and nest patterns: `some(ok(n))`, `err(not_found(id))`.
- Use braces when a case does several things. **A braced block does not produce a value.** To get a value, write a single expression.

Patterns can say more: a range, several alternatives, the fields of a record, the items of a list, and a condition.

```x
record Order {
    total: I64
    paid: Bool
}

fn grade(score: I64) -> String {
    return match score {
        90..=100 => "excellent"
        60..90 => "passed"
        n if n < 0 or n > 100 => "not a score: \{n}"
        _ => "failed"
    }
}

fn status(o: Order) -> String {
    return match o {
        Order { paid: true, .. } => "paid"
        Order { total: 0, .. } => "nothing to pay"
        Order { total, .. } => "\{total} to pay"
    }
}

fn run(words: List[String]) -> String {
    return match words {
        [] | ["help"] => "usage"
        ["add", name] => "add \{name}"
        ["remove", ..names] => "remove \{names.len()}"
        [other, ..] => "unknown: \{other}"
    }
}
```

- `60..90` leaves out 90 and `90..=100` includes 100. Characters work too: `'a'..='z'`.
- `|` means any one of several patterns. Each of them must bind the same names.
- A condition follows `if`. When it is false, matching continues with the next line.
- Writing `total` inside a record takes that field out under the same name. End with `..` when you do not list every field.
- In a list, `..` stands for any number of items, and `..names` puts them in a new list.
- The first line that fits is used. The compiler warns when a line can never be reached.

## Recursive types

Represent `-(2 + 3)` as a tree. Addition has two children, negation has one, and a number is a leaf.

```x
choice Expr {
    num(value: F64)
    add(left: Expr, right: Expr)
    neg(inner: Expr)
}

fn eval(e: Expr) -> F64 {
    return match e {
        num(value) => value
        add(left, right) => eval(e: left) + eval(e: right)
        neg(inner) => -eval(e: inner)
    }
}

fn example() -> F64 {
    const sum = Expr.add(left: Expr.num(2.0), right: Expr.num(3.0))
    return eval(e: Expr.neg(sum))
}
```

`example()` returns `-5.0`. Each call to `eval` descends one level until it reaches a number. A record can also contain itself. In `record Node { next: Option[Node] }`, `none` marks the end of the chain. Two types can contain each other. Changing a copy leaves the original tree intact.

With `record Node { next: Node }` you could never construct the last node, so the compiler reports `X0326`. For a long sequence of items, a `List` is faster and uses less memory.

Saved data supports up to 10,000 levels of nesting. Remote calls allow 100 levels. JSON tool arguments typically fit about 60 to 90 levels, depending on their shape. Comparing or formatting a very deep value can exhaust the stack and disconnect the strand.

## Lists

```x 语句
var nums = [5, 3, 8]
nums.push(1)
const first = nums[0]
const maybe = nums.get(10)
const big = nums.filter(|n| n > 2)
const twice = big.map(|n| n * 2)
const sorted = twice.sorted()
log("\{first} \{maybe} \{sorted}, largest \{sorted.last()}")
set nums[0] = 9
```

- `nums[0]` takes the first item. If the position does not exist, the program stops. When you are not sure, use `get`, which gives an `Option`.
- `|n| n > 2` is a small function. It can only be written directly inside the parentheses of list methods such as `map` and `filter`.

With a list of records, these are the usual tools:

```x
/// One expense.
pub record Entry {
    /// The category.
    kind: String
    /// The amount.
    amount: I64
}

fn report(entries: List[Entry]) -> String {
    const total = entries.map(|e| e.amount).sum()
    const top = entries.sorted_by(|e| -e.amount).take(3)
    const food = entries.find(|e| e.kind == "food")
    const kinds = entries.group_by(|e| e.kind)
    return "Total \{total}, top three \{top}, first food entry \{food}, \{kinds.len()} categories"
}
```

- `sorted_by` sorts by the value you give, smallest first. A minus sign in front reverses the order.
- `group_by` gives a map from each category to a list. The next section covers maps.
- `sorted_with(|a, b| ...)` lets you say which item goes first, so you can sort by several things at once.
- `slice(start: 2, end: 5)` takes part of a list, `chunks(3)` splits it into groups of three, `unique()` removes duplicates, and `partition(|x| ...)` splits it into `matched` and `rest`.
- Write `for i, x in xs {` for the index and value. In `for i, c in s.chars() {` the index counts characters, starting at zero.
- `find` returns the first match, `count` counts matches, and `min_by` and `max_by` return the smallest and largest item.
- The [reference](11-reference.md) lists every method. Apart from the few marked there as modifying, they return a new result and leave the original list alone.
- A list is a value, not a reference. After `const old = xs`, changing `xs` does not change `old`. The same goes for lists passed to functions.

## Maps: looking things up by name

```x 语句
var stock: Map[String, I64] = Map.new()
stock.insert(key: "apple", value: 3)
stock.insert(key: "pear", value: 5)
const pears = stock.get("pear").unwrap_or(0)
for name in stock.keys() {
    log("\{name}: \{stock.get(name).unwrap_or(0)} left")
}
log("\{pears}")
```

`stock["pear"]` returns the count directly. A missing key stops the strand. `keys()` returns names in the order they were added.

To get both the name and the value, use two names. The loop visits the original entries in insertion order, even if the body changes the map. `map_values` replaces each value.

```x 语句
var stock: Map[String, I64] = Map.new()
stock.insert(key: "apple", value: 3)
for name, count in stock {
    log("\{name}: \{count} left")
}
const doubled = stock.map_values(|n| n * 2)
log("\{doubled}")
```

## IDs that cannot be mixed up

```x
/// A user ID.
pub distinct UserId = U64

/// An order ID.
pub distinct OrderId = U64

fn owner_line(user: UserId, order: OrderId) -> String {
    return "Order \{order.value} of user \{user.value}"
}

fn demo() -> String {
    return owner_line(user: UserId(7), order: OrderId(1001))
}
```

`distinct` defines a new type that still holds a number inside. Take it out with `.value`. Passing an order ID where a user ID is expected is a compile error. Values of the same type can be added, subtracted and compared.

## Limiting range and length

```x
/// One line of an order.
pub record Line {
    title: String len 1..=50
    count: I64 in 1..=99
}

fn bigger(line: Line) -> Line {
    var next = line
    set next.count = next.count + 1
    return next
}
```

- Numbers use `in`, as in `I64 in 1..=99`, with the smaller bound first. Text and lists use `len`, as in `String len 1..=50` (counted in characters) or `List[Line] len 1..=20`.
- The limit is checked when the record is created and whenever `set` changes it. Calling `bigger` when `count` is already 99 breaks the strand on the spot, so it never carries on with a wrong number.
- Limits also work on the types of parameters, return values, `const`, `var` and `keep`.
- Tool parameters behave differently. An out-of-range value only rejects that one call, and the strand keeps running. The same applies when another strand calls your interface.
- Data from outside may be out of range. Check it before use, or use `json.decode`, which reports out-of-range values as an ordinary error.

## Functions that work for any type

```x
fn largest[T: Order](items: List[T]) -> Option[T] {
    var best = items.first()?
    for item in items {
        if item > best {
            set best = item
        }
    }
    return some(best)
}

fn demo() -> String {
    const n = largest([3, 9, 2])
    const s = largest(["b", "c", "a"])
    return "\{n} \{s}"
}
```

`T` stands for any type, and `: Order` requires that its values can be compared by size. There are only four such requirements: `Eq` for equality, `Order` for ordering, `Hash` for use as a map key, and `Json` for conversion to JSON.
