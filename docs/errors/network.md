## X0480  Missing network permission

Declare the destination required by a network dependency in the package manifest. The host must also grant access before a connection can be made.

```x error X0480
// file: x.pack
pack app @1.0.0

// file: main.x
use std.net

/// Example.
strand Demo @1 {
    need http: net.Http@1
}
```

```x
// file: x.pack
pack app @1.0.0
allow net "example.org"

// file: main.x
use std.net

/// Example.
strand Demo @1 {
    need http: net.Http@1
}
```

## X0481  Listener target cannot serve requests

Point the listener to a strand and its provided handler key. Check both names in the manifest.

```x error X0481
// file: x.pack
pack app @1.0.0
listen ":8090" to Demo.site

// file: main.x
use std.net

/// Example.
strand Demo @1 {
    /// Incoming requests.
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: req.path())
    }
}
```

```x
// file: x.pack
pack app @1.0.0
listen ":8090" to Demo.web

// file: main.x
use std.net

/// Example.
strand Demo @1 {
    /// Incoming requests.
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: req.path())
    }
}
```

## X0482  A dependency cannot start a listener

Only the root package controls listeners. This warning tells you that a dependency requested a listener that the host will ignore. Remove the declaration from the dependency.

```x error X0482
// file: x.pack
pack app @1.0.0
depend lib from path "lib"

// file: main.x
const n = 1

// file: lib/x.pack
pack lib @1.0.0
listen ":8090" to Demo.web

// file: lib/main.x
use std.net

/// Example.
strand Demo @1 {
    /// Incoming requests.
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: req.path())
    }
}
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
use std.net

/// Example.
strand Demo @1 {
    /// Incoming requests.
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response.of_text(body: req.path())
    }
}
```

## X0483  A dependency requests an ungranted key

The root package must explicitly grant a dependency access to a named key. Review the request before adding a grant. Put only the key name in the manifest. Here the root `x.pack` needs `allow key "model" for lib` if you approve access.

```x error X0483
// file: x.pack
pack app @1.0.0
depend lib from path "lib"
allow net "example.org" for lib

// file: main.x
const n = 1

// file: lib/x.pack
pack lib @1.0.0
allow net "example.org"
allow key "model"

// file: lib/main.x
use std.net

/// Example.
strand Demo @1 {
    need http: net.Http@1
}
```

```x
// file: x.pack
pack app @1.0.0
depend lib from path "lib"
allow net "example.org" for lib
allow key "model" for lib

// file: main.x
const n = 1

// file: lib/x.pack
pack lib @1.0.0
allow net "example.org"
allow key "model"

// file: lib/main.x
use std.net

/// Example.
strand Demo @1 {
    need http: net.Http@1
}
```

## X0484  Invalid startup tool

A package can name a single startup tool. Use the exact strand and tool names with the required startup signature.

```x error X0484
// file: x.pack
pack app @1.0.0
start Demo.main

// file: main.x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool run(args: List[String]) -> I64 {
        return args.len()
    }
}
```

```x
// file: x.pack
pack app @1.0.0
start Demo.run

// file: main.x
/// Example.
strand Demo @1 {
    /// Run the example.
    tool run(args: List[String]) -> I64 {
        return args.len()
    }
}
```

## X0490  Operation cannot run remotely

A remote interface supports ordinary function calls. Keep reversible actions and paid operations on the local side.

```x error X0490
/// Counter.
interface Counter @1 remote {
    /// Read the counter.
    act clear()
}
```

```x
/// Counter.
interface Counter @1 remote {
    /// Read the counter.
    fn read() -> I64
}
```

## X0491  Type cannot cross the remote boundary

A preview requires a local approval handle. Send the proposed data over the wire and manage approval locally.

```x error X0491
/// Counter.
interface Counter @1 remote {
    /// Read the counter.
    fn read() -> Preview[I64]
}
```

```x
/// Counter.
interface Counter @1 remote {
    /// Read the counter.
    fn read() -> I64
}
```

## X0492  Nested constraint on the wire

Only the outer parameter of a remote call can carry a range or length constraint. Validate individual fields in the implementation. Remote calls also reject records with private fields. Send only the public data in a separate record.

```x error X0492
record Box {
    n: I64 in 0..=9
}

/// Counter.
interface Counter @1 remote {
    /// Read the counter.
    fn read(b: Box) -> I64
}
```

```x
/// Counter.
interface Counter @1 remote {
    /// Read the counter.
    fn read(n: I64 in 0..=9) -> I64
}
```
