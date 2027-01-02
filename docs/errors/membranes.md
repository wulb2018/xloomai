## X0610  Read-only membrane field

A read-only field can be observed but cannot accept a write. Read the current value or use a field designated for writing.

```x error X0610
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 0 read
}

/// Example.
strand Demo @1 {
    need m: Meter@1
    weave {
        m.n <~ 1
    }
}
```

```x
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 0 read
}

/// Example.
strand Demo @1 {
    need m: Meter@1
    weave {
        log("\{m.n}")
    }
}
```

## X0611  Wrong kind of membrane write

Write a whole membrane field with `<~` so its change can be undone. Use `set` for local variables.

```x error X0611
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 0 write
}

/// Example.
strand Demo @1 {
    need m: Meter@1
    weave {
        set m.n = 1
    }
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

## X0612  Field cannot use shared memory

A shared field needs a fixed representation. Use a numeric identifier in place of a string stored in process memory.

```x error X0612
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field label: String at 0 read
}
```

```x
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field id: I64 at 0 read
}
```

## X0613  Misaligned field offset

Align the byte offset to the field type. A 64-bit integer needs a multiple of eight. Check the producer’s actual layout before changing the offset.

```x error X0613
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 1 read
}
```

```x
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 8 read
}
```

## X0614  Fields overlap in memory

Reserve a separate byte range for each field. Count the entire width of the preceding field before placing the next one.

```x error X0614
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field a: I64 at 0 read
    field b: I32 at 4 read
}
```

```x
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field a: I64 at 0 read
    field b: I32 at 8 read
}
```

## X0615  Wait needs a scalar membrane field

To observe a change, compare a scalar membrane field to its previous value with `!=`. Use a timed wait for a simple delay.

```x error X0615
/// Example.
strand Demo @1 {
    var n: I64 = 0
    /// Run the example.
    tool run() {
        wait n != 0
    }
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
    /// Run the example.
    tool run() {
        wait m.n != 0
    }
}
```
