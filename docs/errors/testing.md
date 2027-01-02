## X0470  Test needs a concrete strand

Give `weave` a strand name that the test can instantiate. A record describes data and cannot run tools.

```x error X0470
// file: guide_test.x
record Box {
    n: I64
}

test "open" {
    const h = weave Box
    expect h.read() == 1
}
```

```x
// file: guide_test.x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> I64 {
        return 1
    }
}

test "read" {
    const h = weave Demo
    expect h.read() == 1
}
```

## X0471  Unknown tool on a test handle

A test handle exposes the tools and provided keys of its strand. Check the tool name against the declaration.

```x error X0471
// file: guide_test.x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> I64 {
        return 1
    }
}

test "read" {
    const h = weave Demo
    expect h.get() == 1
}
```

```x
// file: guide_test.x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> I64 {
        return 1
    }
}

test "read" {
    const h = weave Demo
    expect h.read() == 1
}
```

## X0472  Preview tools are now available in tests

Only older versions of X reported this error. If it appears, run `x --version` and update the compiler on your path. A test can now inspect a draft and approve or discard it.

```x
// file: guide_test.x
/// Counter.
strand Counter @1 {
    var n: I64 = 1

    /// Reset.
    tool reset() -> Preview[I64] {
        draft {
            return n
        }
        apply(plan) {
            set n = n - plan
        }
    }
}

test "preview in test" {
    const c = weave Counter
    const d = c.reset()
    expect d.value == 1
    expect d.approve() == ok(())
}
```

## X0473  Testing module in a regular file

Import `std.testing` only in a file ending in `_test.x`. Keep test helpers with the tests that use them.

```x error X0473
use std.testing

const count = 1
```

```x
const count = 1
```

## X0474  Test setup inside parallel work

Create and remove test strands in sequence. Weave the strand before starting parallel calls.

```x error X0474
// file: guide_test.x
use std.testing

/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> I64 {
        return 1
    }
}

test "read" {
    const h = weave Demo
    const pair = together {
        left: testing.remove(h)
        right: 1
    }
    expect pair.right == 1
}
```

```x
// file: guide_test.x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool read() -> I64 {
        return 1
    }
}

test "read" {
    const h = weave Demo
    expect h.read() == 1
}
```
