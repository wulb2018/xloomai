## X0820  Two strands claim the same field

This is reported when a strand is woven into a running program. `x check` does not report it. Only one strand can write an exclusive membrane field. Let the second strand read the field or assign it a separate range.

```x weave X0820
/// Shared counter.
membrane Meter @1 {
    from shared "XGuideCounter"
    field n: I64 at 0 write
}

/// Example.
strand First @1 {
    need m: Meter@1
    weave {
        m.n <~ 1
    }
}

/// Example.
strand Second @1 {
    need m: Meter@1
    weave {
        m.n <~ 2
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
strand First @1 {
    need m: Meter@1
    weave {
        m.n <~ 1
    }
}

/// Example.
strand Second @1 {
    need m: Meter@1
    weave {
        log("\{m.n}")
    }
}
```

## X0821  Two strands claim an exclusive action

This is reported when a strand is woven into a running program. `x check` does not report it. The two clients need exclusive access to the same provider to undo their actions. Keep one owner and give the other a read operation or a different provider.

```x weave X0821
/// Counter.
interface Counter @1 {
    /// Clear the counter.
    act clear() -> I64
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Store @1 {
    /// The counter.
    give counter: Counter@1
    weave {
        provide counter = self
    }
    var n: I64 = 3
    fn read() -> I64 {
        return n
    }
    act clear() -> I64 {
        forward {
            const old = n
            set n = 0
            return old
        }
        backward(old) {
            set n = old
        }
    }
}

/// Example.
strand First @1 {
    need counter: Counter@1
    weave {
        do counter.clear()
    }
}

/// Example.
strand Second @1 {
    need counter: Counter@1
    weave {
        do counter.clear()
    }
}
```

```x
/// Counter.
interface Counter @1 {
    /// Clear the counter.
    act clear() -> I64
    /// Read the counter.
    fn read() -> I64
}

/// Example.
strand Store @1 {
    /// The counter.
    give counter: Counter@1
    weave {
        provide counter = self
    }
    var n: I64 = 3
    fn read() -> I64 {
        return n
    }
    act clear() -> I64 {
        forward {
            const old = n
            set n = 0
            return old
        }
        backward(old) {
            set n = old
        }
    }
}

/// Example.
strand First @1 {
    need counter: Counter@1
    weave {
        do counter.clear()
    }
}

/// Example.
strand Second @1 {
    need counter: Counter@1
    weave {
        log("\{counter.read()}")
    }
}
```

## X0901  A declaration needs documentation

A strand needs a documentation comment. Write a brief description directly above its declaration.

```x error X0901
strand Count @1 {
    var n: I64 = 0
}
```

```x
/// Count visits.
strand Count @1 {
    var n: I64 = 0
}
```

## X0902  The comment names an unknown parameter

Parameter names in a documentation comment must match the signature. Update the comment after renaming a parameter.

```x error X0902
/// Double a number.
/// value: input
pub fn twice(n: I64) -> I64 {
    return n + n
}
```

```x
/// Double a number.
/// n: input
pub fn twice(n: I64) -> I64 {
    return n + n
}
```

## X0903  A documentation comment has no declaration

A comment starting with three slashes belongs to the next declaration. Use two slashes for a standalone note.

```x error X0903
const size = 5
/// Five entries.
```

```x
const size = 5
// Five entries.
```
