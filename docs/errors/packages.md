## X0101  Type name needs UpperCamel

Start a type name with a capital letter. Capitalize the start of each word.

```x error X0101
record box {
    n: I64
}
```

```x
record Box {
    n: I64
}
```

## X0102  An assignment needs set

Use `set` to change a variable. A bare equals sign belongs in a declaration.

```x error X0102
fn demo() {
    var n = 0
    n = 1
    log("\{n}")
}
```

```x
fn demo() {
    var n = 0
    set n = 1
    log("\{n}")
}
```

## X0103  Value name needs snake_case

Use lowercase letters for value names. Separate words with underscores.

```x error X0103
const maxSize = 8
```

```x
const max_size = 8
```

## X0120  Unknown type constraint

Use one of the supported constraints, such as `Eq` for equality. A name borrowed from another language may have a different spelling in X.

```x error X0120
fn same[T: Equal](x: T) -> Bool {
    return x == x
}
```

```x
fn same[T: Eq](x: T) -> Bool {
    return x == x
}
```

## X0130  Conversion can lose information

Use `widen` only when every input fits. Use `narrow` and handle a possible failure when converting to a smaller type. Both -1 and 256 fall outside the range of `U8`. The corrected function returns the result so its caller can handle failure.

```x error X0130
fn get(x: I64) -> U8 {
    return widen[U8](x)
}
```

```x
fn get(x: I64) -> Result[U8, RangeErr] {
    return narrow[U8](x)
}
```

## X0140  Method belongs to another module

Declare a method in the module that defines the receiver type. For an existing library type, use a regular function.

```x error X0140
fn (s: String) size() -> I64 {
    return s.len()
}
```

```x
fn size(s: String) -> I64 {
    return s.len()
}
```

## X0141  Method and field have the same name

A field and a method need separate names. Keep the field name and describe the operation with a verb.

```x error X0141
record Box {
    n: I64
}

fn (b: Box) n() -> I64 {
    return b.n + 1
}
```

```x
record Box {
    n: I64
}

fn (b: Box) next() -> I64 {
    return b.n + 1
}
```

## X0150  Invalid package manifest

Start `x.pack` with the package name and a version. Write all three version numbers.

```x error X0150
// file: x.pack
pack app @1

// file: main.x
const n = 1
```

```x
// file: x.pack
pack app @1.0.0

// file: main.x
const n = 1
```

## X0151  Dependency cannot be loaded

A path dependency needs a matching package at the named path. Resolve the path from the directory containing `x.pack`.

```x error X0151
// file: x.pack
pack app @1.0.0
depend lib from path "lib"

// file: main.x
const n = 1
```

```x
// file: x.pack
pack app @1.0.0
depend lib from path "lib"

// file: main.x
const n = 1

// file: lib/x.pack
pack lib @1.0.0

// file: lib/main.x
const m = 2
```

## X0152  Packages depend on each other

A package cannot depend on itself, even through another package. Here the library path points back to the current directory. Remove the unused dependency or point it at a separate package.

```x error X0152
// file: x.pack
pack app @1.0.0
depend lib from path "."

// file: main.x
const n = 1
```

```x
// file: x.pack
pack app @1.0.0

// file: main.x
const n = 1
```

## X0153  Invalid module directory name

A module directory uses snake_case. Rename mixed-case directories and update their imports.

```x error X0153
// file: x.pack
pack app @1.0.0

// file: MyLib/a.x
const n = 1
```

```x
// file: x.pack
pack app @1.0.0

// file: my_lib/a.x
const n = 1
```
