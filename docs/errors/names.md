## X0160  Module cannot be found

The module named by `use` must exist. Check the package name and the path to the module.

```x error X0160
use std.jso

const n = 1
```

```x
use std.json

fn get() -> String {
    return json.encode(1)
}
```

## X0161  An import name is already taken

Each import needs a unique local name. Remove repeated imports or rename the conflicting declaration.

```x error X0161
use std.json
use std.json

fn get() -> String {
    return json.encode(1)
}
```

```x
use std.json

fn get() -> String {
    return json.encode(1)
}
```

## X0162  Unused import

Import only modules used in the file. Remove the import if the last call moved elsewhere.

```x error X0162
use std.json

const n = 1
```

```x
const n = 1
```

## X0163  Module imports itself

Declarations in the same module are already in scope. Refer to them directly without importing the module.

```x error X0163
// file: x.pack
pack app @1.0.0

// file: shapes/a.x
use app.shapes

const n = 1
```

```x
// file: x.pack
pack app @1.0.0

// file: shapes/a.x
const n = 1
```

## X0164  Native declaration outside the standard library

Only the standard library can declare a native function. Write the body in X or use a supported library call.

```x error X0164
native fn next(n: I64) -> I64
```

```x
fn next(n: I64) -> I64 {
    return n + 1
}
```

## X0170  Unknown name

Use a name that is in scope at this point. Check for a typo or a missing declaration.

```x error X0170
fn get(total: I64) -> I64 {
    return count
}
```

```x
fn get(total: I64) -> I64 {
    return total
}
```

## X0171  Declaration is private to another module

Only public declarations are visible through an import. Mark the intended entry point with `pub` in its defining module. A public record can still have private fields. Construct it through a public function in its module and match only public fields with `..`.

```x error X0171
// file: x.pack
pack app @1.0.0

// file: lib/a.x
/// Read the count.
fn get() -> I64 {
    return 1
}

// file: app/a.x
use app.lib

fn get() -> I64 {
    return lib.get()
}
```

```x
// file: x.pack
pack app @1.0.0

// file: lib/a.x
/// Read the count.
pub fn get() -> I64 {
    return 1
}

// file: app/a.x
use app.lib

fn get() -> I64 {
    return lib.get()
}
```

## X0172  Duplicate declaration

Each name can be declared once in the same scope. Give separate values separate names.

```x error X0172
const n = 1
const n = 2
```

```x
const n = 1
const m = 2
```

## X0173  Name hides another declaration

Local names must stay distinct from names already in scope. Give the computed result a new name.

```x error X0173
fn next(n: I64) -> I64 {
    const n = n + 1
    return n
}
```

```x
fn next(n: I64) -> I64 {
    const result = n + 1
    return result
}
```

## X0174  Local value is never used

Read each value that you bind. Remove the binding when the calculation is unnecessary.

```x error X0174
fn one() -> I64 {
    const n = 2
    return 1
}
```

```x
fn one() -> I64 {
    return 1
}
```

## X0175  Name used in the wrong role

A type names a kind of value. To get a record value, supply its fields.

```x error X0175
record Box {
    n: I64
}

fn get() -> Box {
    return Box
}
```

```x
record Box {
    n: I64
}

fn get() -> Box {
    return Box { n: 1 }
}
```

## X0176  Interface version does not match

A dependency must request the version declared by the interface. Compare the number following `@` on both sides.

```x error X0176
/// Counter.
interface Counter @1 {
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Demo @1 {
    need c: Counter@2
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
}
```

## X0177  Self outside a strand

Use `self` inside a strand. A method on a record refers to its receiver by the name in its signature.

```x error X0177
record Box {
    n: I64
}

fn (b: Box) read() -> I64 {
    return self.n
}
```

```x
record Box {
    n: I64
}

fn (b: Box) read() -> I64 {
    return b.n
}
```

## X0201  Arguments need names

Label every argument when passing two or more. Take the labels from the function signature.

```x error X0201
fn plus(x: I64, y: I64) -> I64 {
    return x + y
}

fn get() -> I64 {
    return plus(2, 3)
}
```

```x
fn plus(x: I64, y: I64) -> I64 {
    return x + y
}

fn get() -> I64 {
    return plus(x: 2, y: 3)
}
```

## X0202  Missing argument

Supply a value for every parameter. Check the signature for a parameter added since the call was written.

```x error X0202
fn plus(x: I64, y: I64) -> I64 {
    return x + y
}

fn get() -> I64 {
    return plus(x: 2)
}
```

```x
fn plus(x: I64, y: I64) -> I64 {
    return x + y
}

fn get() -> I64 {
    return plus(x: 2, y: 3)
}
```

## X0203  Unexpected argument

An argument label must name a parameter of the function. Check the spelling and remove extra arguments.

```x error X0203
fn plus(x: I64, y: I64) -> I64 {
    return x + y
}

fn get() -> I64 {
    return plus(x: 2, y: 3, z: 4)
}
```

```x
fn plus(x: I64, y: I64) -> I64 {
    return x + y
}

fn get() -> I64 {
    return plus(x: 2, y: 3)
}
```

## X0204  Record fields do not match

Supply each required field exactly once. You can omit a field if its declaration provides a default.

```x error X0204
record Box {
    n: I64
}

fn get() -> Box {
    return Box {}
}
```

```x
record Box {
    n: I64
}

fn get() -> Box {
    return Box { n: 1 }
}
```
