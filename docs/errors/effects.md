## X0710  Temporary value outlives its call

A strand can retain data after a tool returns. Copy a temporary string into strand storage before saving it.

```x error X0710
/// Example.
strand Demo @1 {
    var title: String = ""
    /// Run the example.
    tool save(name: String) {
        set title = name
    }
}
```

```x
/// Example.
strand Demo @1 {
    var title: String = ""
    /// Run the example.
    tool save(name: String) {
        set title = copy(name)
    }
}
```

## X0711  Method needs a mutable receiver

A method that changes its receiver needs a variable. Use `var` when building a list one item at a time.

```x error X0711
fn demo() {
    const xs: List[I64] = []
    xs.push(1)
}
```

```x
fn demo() {
    var xs: List[I64] = []
    xs.push(1)
}
```

## X0712  Assignment target cannot change

A constant keeps its original value. Declare a variable if you intend to assign a new value later.

```x error X0712
fn demo() {
    const n = 0
    set n = 1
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

## X0713  Resource needs an opening call

Acquire a resource directly from its provider. A numeric identifier cannot establish ownership or arrange cleanup.

```x error X0713
use std.system

/// Example.
strand Demo @1 {
    need files: system.Readers@1
    /// Run the example.
    tool read() -> Result[I64, system.SystemErr] {
        resource r = system.ReaderId(1)
        const offset = files.position(r)?
        files.close(r)
        return ok(offset)
    }
}
```

```x
use std.system

/// Example.
strand Demo @1 {
    need files: system.Readers@1
    /// Run the example.
    tool read() -> Result[I64, system.SystemErr] {
        resource r = files.open("notes.txt")?
        const offset = files.position(r)?
        files.close(r)
        return ok(offset)
    }
}
```

## X0714  Resource used as an ordinary value

Keep a resource with its original provider. Call an operation on the provider to query it instead of reading the identifier. The handle `r` refers to an open file. Use `files.position(r)?` to get the byte offset.

```x error X0714
use std.system

/// Example.
strand Demo @1 {
    need files: system.Readers@1
    /// Run the example.
    tool read() -> Result[I64, system.SystemErr] {
        resource r = files.open("notes.txt")?
        const offset = r.value
        files.close(r)
        return ok(offset)
    }
}
```

```x
use std.system

/// Example.
strand Demo @1 {
    need files: system.Readers@1
    /// Run the example.
    tool read() -> Result[I64, system.SystemErr] {
        resource r = files.open("notes.txt")?
        const offset = files.position(r)?
        files.close(r)
        return ok(offset)
    }
}
```

## X0715  Resource may be closed

After closing a resource, no path may use it again. Read the position before closing the reader.

```x error X0715
use std.system

/// Example.
strand Demo @1 {
    need files: system.Readers@1
    /// Run the example.
    tool read() -> Result[I64, system.SystemErr] {
        resource r = files.open("notes.txt")?
        files.close(r)
        const offset = files.position(r)?
        return ok(offset)
    }
}
```

```x
use std.system

/// Example.
strand Demo @1 {
    need files: system.Readers@1
    /// Run the example.
    tool read() -> Result[I64, system.SystemErr] {
        resource r = files.open("notes.txt")?
        const offset = files.position(r)?
        files.close(r)
        return ok(offset)
    }
}
```

## X0716  Resource interface lacks a valid operation

A resource interface pairs `open` with `close`. Pass the same distinct identifier type to both operations.

```x error X0716
distinct Ticket = I64

/// Counter.
interface Counter @1 resource {
    /// Read the counter.
    fn open() -> Result[Ticket, String]
}
```

```x
distinct Ticket = I64

/// Counter.
interface Counter @1 resource {
    /// Read the counter.
    fn open() -> Result[Ticket, String]
    /// Release the ticket.
    fn close(id: Ticket)
}
```

## X0717  An item may move while a method waits

Another call can grow the list or remove the item during a wait. A `var` method would then write to the wrong place. This applies to items in strand fields and mutable receivers, including fields inside list or map items.

```x error X0717
record Cell {
    n: I64
}

fn (var c: Cell) change() {
    wait 1ms
    set c.n = c.n + 1
}

/// Test.
strand Demo @1 {
    var items: List[Cell] = [Cell { n: 1 }]

    /// Test.
    tool run() -> I64 {
        items[0].change()
        return items[0].n
    }
}
```

Wait before looking up the item. Then make the change in a method that returns without waiting.

```x
record Cell {
    n: I64
}

fn (var c: Cell) change() {
    set c.n = c.n + 1
}

/// Test.
strand Demo @1 {
    var items: List[Cell] = [Cell { n: 1 }]

    /// Test.
    tool run() -> I64 {
        wait 1ms
        items[0].change()
        return items[0].n
    }
}
```
