# 5. Strands

An X application is made of strands. Each strand does one job, has its own state, and deals with other strands through **interfaces**.

## What is in a strand

```x
/// Keeps accounts.
strand Ledger @1 {
    keep total: I64 = 0
    var today: I64 = 0

    /// Records an entry and returns the new balance.
    /// amount: the amount in cents, negative for spending
    /// note: what it was for
    tool add(amount: I64, note: String len 1..=50) -> I64 {
        set total = total + amount
        set today = today + 1
        log("\{note}: \{dollars(amount)}")
        return total
    }

    /// The current balance.
    tool balance() -> I64 {
        return total
    }

    fn dollars(cents: I64) -> String {
        return "\{cents / 100} dollars"
    }
}
```

| Keyword | Meaning |
|---|---|
| `keep` | State that survives when a new version takes over |
| `var` | State that starts over each time the strand starts |
| `tool` | A tool that users and models can call |
| `fn` | A function used only inside this strand |

**Whether state survives closing the program depends on how you start it.** With `--state directory`, `keep` values are stored in that directory and picked up the next time you start with it. Without it, they are gone when the program closes. Software made with the IDE always saves them. Do not put passwords, pictures or very large content into `keep`.

A strand does one thing at a time, so its own state needs no locks. Different strands run at the same time.

A strand can also contain `const`, `act` ([chapter 6](06-effects.md)) and `migrate` ([chapter 10](10-upgrade.md)). Members of a strand are never marked `pub`. Tools are public already, and functions meant for other strands belong in an interface.

## Write tools for the model that reads them

From the tool's name, doc comment, parameter types and limits, the compiler generates the description a model sees. `x tools directory` prints it. Three things make a good one:

- Say what the tool does, when to use it and what it returns.
- Give every parameter a line `/// name: description`, including its unit.
- Limit ranges where you can: `I64 in 1..=100`, `String len 1..=50`. Outside the limits the tool does not run at all.

Models pass parameters as JSON. For most types the form is obvious. These need attention:

| In X | In JSON |
|---|---|
| `Duration` | `"8s"`, `"250ms"` |
| `Bytes` | Base64 text |
| `Option` | Leave it out or write `null` |
| Choices | `"cash"`, or with data `{"card": {"last4": "1234"}}` |
| `Map[String, V]` | An object. When keys are not text, `[[key, value], ...]` |
| `Result` | `{"ok": ...}` or `{"err": ...}` |

Parameters and results cannot contain interfaces, `json.Value` or `Option[Option[T]]`, which have no such JSON form (X0409).

## Storing into state needs `copy`

```x
/// Sticky notes.
strand Notes @1 {
    keep items: List[String] = []

    /// Adds a note.
    tool add(body: String) {
        items.push(copy(body))
    }

    /// All notes.
    tool all() -> List[String] {
        return items
    }
}
```

Text and lists passed into a call live in temporary memory that is reclaimed when the call ends. To keep them, write `copy(...)`. The compiler reminds you if you forget. Numbers and `Bool` do not need it.

## Interfaces: how strands connect

Two strands never know each other directly. One **gives** an interface, the other **needs** it, and the host pairs them at run time.

```x
/// Somewhere to post messages.
interface Messenger @1 {
    /// Posts a message and returns how many characters were sent.
    /// body: the message
    fn post(body: String) -> I64
}

/// Posts to the log.
strand LogMessenger @1 {
    /// Somewhere to post messages.
    give messenger: Messenger@1

    weave {
        provide messenger = self
    }

    fn post(body: String) -> I64 {
        log(body)
        return body.chars().len()
    }
}

/// The daily greeting.
strand Morning @1 {
    need messenger: Messenger@1

    /// Sends today's greeting.
    /// name: the person's name
    tool say(name: String) -> I64 {
        return messenger.post("Good morning, \{name}")
    }
}
```

- An `interface` lists functions without saying how they work.
- `give name: Interface@version` declares that the strand provides it. The strand must implement every function in the interface, with the same parameter names and types.
- `weave { }` runs when the strand starts. `provide messenger = self` means "I provide it myself".
- `need name: Interface@version` declares a dependency. Until some strand provides it, this strand waits.
- **The names on both sides must match.** Both say `messenger` above, so they are paired. If one said `messenger` and the other `sender`, you would get "缺少依赖" (missing dependency).

What you gain: replace `LogMessenger` with a strand that sends chat messages and `Morning` does not change at all. In tests, use a fake strand and nothing is really sent.

## Dependencies that come and go

A dependency is required by default. When it leaves, the strand pauses. When it returns, the strand starts again. With `optional` the strand does not pause, but the dependency can only be used inside `during`:

```x
/// A signal lamp on the screen.
interface Lamp @1 {
    /// Turns it on.
    /// color: the color
    act turn_on(color: String)
}

/// Shows the working status.
strand Status @1 {
    need lamp: Lamp@1 optional

    during lamp {
        do lamp.turn_on("green")
    }
}
```

`during lamp` means "while the lamp is there". The block runs when the lamp arrives. When the lamp leaves, or this strand is taken out, everything done in the block is undone automatically.

## Names and versions

`@1` is a version number. Raise it when an interface changes incompatibly, and older strands keep using the old version. A strand's own version matters when you [replace it with a new one](10-upgrade.md).
