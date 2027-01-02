## X0001  Unknown character

Use ASCII characters for names and punctuation. Put other characters inside a string or a comment.

```x error X0001
const n = 1！
```

```x
const n = 1
```

## X0002  Unfinished string or character

Close a string with a double quote. A line break cannot finish an ordinary string.

```x error X0002
const name = "Ada
```

```x
const name = "Ada"
```

## X0003  Unknown escape sequence

A backslash starts an escape inside a string. Double it to include a literal backslash. Here `\l` is the unknown escape.

```x error X0003
const path = "C:\logs"
```

```x
const path = "C:\\logs"
```

## X0004  Malformed number

Put underscores between digits. An underscore at the end leaves a group empty.

```x error X0004
const n = 1_
```

```x
const n = 1
```

## X0005  Unknown number suffix

Only recognized units can follow a number directly. Use a separate name to indicate a count.

```x error X0005
const count = 2items
```

```x
const count = 2
```

## X0006  Unfinished string interpolation

Close the expression inside a string with a brace. The outer quote belongs after that brace.

```x error X0006
const s = "Sum \{1 + 2"
```

```x
const s = "Sum \{1 + 2}"
```

## X0007  Documentation starts mid-line

Give a documentation comment its own line above a declaration. Use two slashes for a trailing note.

```x error X0007
const n = 1 /// count
```

```x
const n = 1 // count
```

## X0010  Tab in source code

Use spaces for indentation. A tab can look aligned in one editor and shift in another.

```x error X0010
fn demo() {
	log("ok")
}
```

```x
fn demo() {
    log("ok")
}
```

## X0012  Indentation does not match the braces

Indent four spaces per level. Start the closing brace at the same depth as the line that opened the block.

```x error X0012
fn get() -> I64 {
  return 2
}
```

```x
fn get() -> I64 {
    return 2
}
```

## X0013  Mismatched brackets

Close the most recent opening bracket with its matching partner. Check the bracket immediately before the reported position.

```x error X0013
const n = (1]
```

```x
const n = 1
```

## X0014  Missing closing bracket

Close every bracket before the end of the file. Check the last block you edited first.

```x error X0014
fn demo() {
    log("ok")
```

```x
fn demo() {
    log("ok")
}
```

## X0020  A required part is missing

A declaration or expression must follow the grammar. For a constant, put an equals sign before the value.

```x error X0020
const n 1
```

```x
const n = 1
```

## X0021  Unexpected semicolon

A newline ends a statement in X. Write the next statement on its own line.

```x error X0021
const n = 1;
```

```x
const n = 1
```

## X0022  Import after a declaration

Place all `use` lines at the beginning of a file. Move an import above the first declaration.

```x error X0022
const n = 1
use std.json
```

```x
use std.json

fn get() -> String {
    return json.encode(1)
}
```

## X0023  A strand is marked public

A strand exposes tools and interfaces through the host. Remove `pub` from the strand declaration.

```x error X0023
/// Demo.
pub strand Demo @1 {
    var n: I64 = 0
}
```

```x
/// Example.
strand Demo @1 {
    var n: I64 = 0
}
```

## X0024  A continuation starts on a new line

Write `else` on the same line as the preceding closing brace. Keep `otherwise` there too.

```x error X0024
fn demo() {
    if true {
        log("yes")
    }
    else {
        log("no")
    }
}
```

```x
fn demo() {
    if true {
        log("yes")
    } else {
        log("no")
    }
}
```

## X0025  Method in the wrong scope

Define a method at file level. Its receiver names the type it belongs to.

```x error X0025
/// Example.
strand Demo @1 {
    fn (b: Box) get() -> I64 {
        return b.n
    }
}
```

```x
record Box {
    n: I64
}

fn (b: Box) get() -> I64 {
    return b.n
}
```

## X0026  Test outside a test file

A test block belongs in a file ending in `_test.x`. Rename the file so the compiler can recognize it.

```x error X0026
// file: demo.x
test "example" {
    expect 1 + 1 == 2
}
```

```x
// file: demo_test.x
test "example" {
    expect 1 + 1 == 2
}
```

## X0027  An assertion outside a test

Use `expect` inside a test block. Move checks of example results into a test file.

```x error X0027
fn demo() {
    expect true
}
```

```x
// file: demo_test.x
test "example" {
    expect true
}
```

## X0028  Parallel work outside a block

Use `together` in a statement block. Move the independent computations into a function.

```x error X0028
const pair = together {
    left: 1
    right: 2
}
```

```x
fn demo() {
    const pair = together {
        left: 1
        right: 2
    }
    log("\{pair.left}")
}
```

## X0029  A hold outside a strand

A `hold` block keeps other calls from changing strand state. Place the block inside the strand that owns that state.

```x error X0029
fn demo() {
    hold {
        log("busy")
    }
}
```

```x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool run() {
        hold {
            log("busy")
        }
    }
}
```

## X0030  Test weaving outside a test

The expression `weave Counter` creates a test handle. Call it inside a test file and use the handle there.

```x error X0030
fn demo() {
    const c = weave Counter
}
```

```x
// file: demo_test.x
/// Example.
strand Counter @1 {
    /// Run the example.
    tool read() -> I64 {
        return 1
    }
}

test "read" {
    const c = weave Counter
    expect c.read() == 1
}
```

## X0031  A deferred call has no immediate result

A call marked `after quiet` runs later. Remove the binding when scheduling it.

```x error X0031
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
        const task = fire out.send("ok")
            compensate none
            after quiet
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
            after quiet
    }
}
```

## X0032  Conflicting changes in one switch

Use one replacement per dependency key. Keep replacement separate from insertion and retirement.

```x error X0032
fn demo() {
    reweave {
        replace worker with "a.xs"
        replace worker with "b.xs"
    }
}
```

```x
use std.upgrade

/// Example.
strand Demo @1 {
    /// Run the example.
    tool install(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            replace self with path
        }
    }
}
```

## X0033  This wait returns no value

Write a timed wait as a statement. Only waiting for a membrane field to change returns the new value.

```x error X0033
/// Example.
strand Demo @1 {
    /// Run the example.
    tool run() {
        const delay = wait 1ms
    }
}
```

```x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool run() {
        wait 1ms
    }
}
```

## X0034  Expression too deeply nested

The parser limits nesting to 256 levels. Remove redundant parentheses or name intermediate results.

```x error X0034
const n = (((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((((1)))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))))
```

```x
const n = 1
```

## X0035  An if expression needs an alternative

An expression must yield a value on either path. Supply an `else` branch of the same type.

```x error X0035
fn get(ready: Bool) -> I64 {
    return if ready { 1 }
}
```

```x
fn get(ready: Bool) -> I64 {
    return if ready { 1 } else { 0 }
}
```
