# 10. Upgrading without stopping

## Replacing a strand

A strand can be replaced by a new version while the program runs, and the other strands keep working. The old version's `keep` values are handed to the new one.

Version 1:

```x
/// A counter.
strand Counter @1 {
    keep value: I64 = 0

    /// Adds one and returns the new value.
    tool bump() -> I64 {
        set value = value + 1
        return value
    }
}
```

Version 2 adds ten each time:

```x
/// A counter.
strand Counter @2 {
    keep value: I64 = 0

    /// Adds ten and returns the new value.
    tool bump() -> I64 {
        set value = value + 10
        return value
    }
}
```

Save them as `v1/counter.x` and `v2/counter.x`, and compile them into two directories:

```powershell
x build v1/counter.x --out build1
```

```powershell
x build v2/counter.x --out build2
```

Add once with version 1, then switch to version 2 and add again:

```powershell
xhost build1/counter.Counter.xs --call-json '1.bump={}' --replace 1 build2/counter.Counter.xs --call-json '1.bump={}'
```

```text
1.bump = 1
1.bump = 11
```

A replacement either succeeds or changes nothing. If the new version fails to start, the old one comes back automatically with its state intact.

During the switch, web requests being answered are finished first, and other calls stopped at a wait are cancelled. What the old version did with `do` is undone, and the new version does it again when it starts. `var` starts over. Only `keep` is handed over.

## When the shape of the state changes

`keep` values of the old and new version are matched by **name**:

| In the new version | Result |
|---|---|
| Same name, same type | Carried over as is |
| A new `keep` was added | Uses its initial value, nothing else to write |
| The type changed | Needs a `migrate`. Without it the host refuses the replacement and the old version keeps running |
| Renamed or removed | The old value is lost, **without a warning** |

Suppose version 1 of a player has `keep settings: Settings`, where `Settings` contains only `name`. Version 2 adds a volume:

```x
/// The settings of version 1, kept only for migration.
record SettingsV1 {
    name: String
}

/// The settings.
record Settings {
    name: String
    volume: I64
}

/// A player.
strand Player @2 {
    keep settings: Settings = Settings { name: "default", volume: 50 }

    migrate settings from SettingsV1 as old {
        return Settings { name: old.name, volume: 50 }
    }

    /// The current settings on one line.
    tool show() -> String {
        return "\{settings.name}, volume \{settings.volume}"
    }
}
```

`migrate` says how the old value becomes the new one. Keep the old record in the source under a different name and write the conversion from it.

- To go straight from version 1 to version 3, you need a `migrate` from version 1. It does not pass through version 2. One `keep` can have several `migrate` blocks with different sources.
- It can only calculate, without using the strand's state, tools or dependencies. If the old data cannot be converted, use `fail("reason")` and the replacement is called off.
- If only the record's name changed and its fields did not, you need nothing.
- Data stored with `--state` is picked up by the same rules at the next start. If it cannot be, the strand does not start and the data is left as it was, never overwritten by initial values. So before changing a `keep`, make a copy of the `--state` directory.

## Letting an application change itself

An application can read and write its own source, run the tests, compile, and switch to the new version. It is usually split into two strands:

- The **controller** stays up. It changes the source and replaces strands.
- The **worker** holds all the features. It is the only one replaced.

The steps are: change the source, test, revert if the tests fail, compile if they pass, then switch. The last step looks like this:

```text
reweave {
    replace work with image
}
```

`work` is the controller's dependency on the worker, and `image` is the compiled file.

This ability is off by default. When starting the program, the user states which strand may change which directory and which strand it may replace. It can only touch source in that directory.

Declare `work` as `optional`, so that the controller does not have to pause while it is replaced. A strand can also replace itself with `replace self with image`. The switch happens after the current call ends. If it does not work out, `upgrade.last_failure()` gives the reason.

When a replacement does not happen, you get an `upgrade.Refused` and the original strand keeps running:

| Reason | Meaning | What to do |
|---|---|---|
| `denied` | Not granted at startup, or the file is outside the granted directory | Add `--allow-manage`, `--allow-reweave` or `--allow-insert` |
| `missing` | No such file | Check the path, which is relative to the granted directory |
| `bad_image` | Not a usable image, or not the same strand | Compile again with the same version of `x` |
| `conflict` | Not possible now: a dependency is missing, a `keep` changed without `migrate`, or the request came from a web page | Read the reason. For web pages, answer the request first and let a long-running tool do the switch |
| `busy` | The previous one is still in progress | Try again shortly |
| `failed` | The new version failed to start and was rolled back | Fix it and try again |
| `rejected` | The new version wants more permissions and the user said no | Tell the user why they are needed |

For a complete example, see [`spec/examples/self_update`](../../../spec/examples/self_update/main.x).

## Installing plugins

An application can add a **new** strand while running, without changing or restarting itself:

```x
use std.upgrade

/// An application.
strand App @1 {
    /// Installs a plugin.
    /// path: the compiled image
    tool install(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            insert path
        }
    }

    /// Removes a plugin.
    /// name: the strand's full name, such as hello.Hello
    tool uninstall(name: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            retire name
        }
    }

    /// Which plugins are installed.
    tool installed() -> List[String] {
        return upgrade.inserted()
    }
}
```

- On success the plugin is already running. If something it needs is not available, it is not installed, and you are told what is missing.
- An application can only remove plugins it installed. When the application is taken out, so are its plugins. When the application is replaced by a new version, they stay.
- To update a plugin, put `retire full_name` and `insert new_image` in the same `reweave` block. The plugin's `keep` values go to the new version.
- Installing is off by default. The user starts the program with `--allow-insert FullNameOfApp=directory` to say where plugins may come from. When a plugin wants the network or a folder, the user is asked each time.
- To have plugins back after a restart, start with `--versions filename`. The file records what was installed, and it is installed again automatically. The image files must stay where they were.

To try it, compile the application and the plugin separately, then start the application and let it install from the `plugins` directory:

```powershell
xhost --allow-insert app.App=plugins --versions plugins.txt build/app.App.xs --call-json '1.install={"path":"hello.Hello.xs"}'
```

For how a plugin adds its features to the application, see the example [`spec/examples/plugins.x`](../../../spec/examples/plugins.x).

### Several plugins of the same kind

Say there are several export formats, each provided by a plugin, and the application calls them in turn. Write `many` on both sides:

```x
/// An export format.
interface Format @1 {
    /// Its name.
    fn name() -> String
}

/// An application.
strand Exporter @1 {
    need formats: Format@1 many

    /// The formats available now.
    tool names() -> List[String] {
        var out: List[String] = []
        for f in formats {
            out.push(f.name())
        }
        return out
    }
}

/// A plugin.
strand Csv @1 {
    /// One of the formats.
    give format: Format@1 many

    weave {
        provide format = self
    }

    fn name() -> String {
        return "csv"
    }
}
```

- With no plugins at all, the application still runs and the loop does nothing. Plugins come in the order they were installed.
- `f` can only be called inside the loop and cannot be stored. A plugin in use is not removed until the loop is done.
- Several plugins may use the same name for their `give`.

For a complete example, see [`spec/examples/formats.x`](../../../spec/examples/formats.x).

## Controlling programs in other languages

Programs written in Go, C, Python or Rust can expose a block of shared memory. X reads and writes the data in it directly, about as fast as its own variables. In X, a `membrane` declares what that memory looks like:

```x
/// Memory exposed by a game engine.
membrane Engine @1 {
    from shared "demo.engine"
    /// The current frame rate.
    field fps: F64 at 0 read
    /// The quality, from 0 (lowest) to 10 (highest).
    field quality: I32 at 8 write
}

/// Lowers the quality when the frame rate drops.
strand Tuner @1 {
    need engine: Engine@1

    weave {
        if engine.fps < 50.0 {
            engine.quality <~ 3
        }
    }

    /// The current frame rate.
    tool fps() -> F64 {
        return engine.fps
    }
}
```

- `at 0` and `at 8` are positions in memory, agreed on with the other program.
- `<~` **overlays** a value. When the strand is taken out, the earlier value is restored automatically. If another program changed it in the meantime, that change is kept.
- `<~` can only be used in `weave` and `during`, and always writes the whole field.
- Fields can hold numbers, `Bool`, and records made of them. Text and lists do not work.
- If the other program is not running yet, the strand waits. With `need engine: Engine@1 optional` the strand runs anyway and uses it inside `during engine { }`.
- Only one strand at a time can write a `write` field. To let several strands each lay a value on top, write `write layered`. The topmost one takes effect.

**Waiting for the other side.** Agree on a sequence number that goes up by one after each write, and wait for the number rather than the contents:

```x
/// Memory exposed by an editor.
membrane Ide @1 {
    from shared "demo.ide"
    /// Goes up by one for each task.
    field seq: U32 at 0 read
    /// The line the cursor is on.
    field line: U32 at 4 read
}

/// Waits for tasks from the editor.
strand Helper @1 {
    need ide: Ide@1
    var last: U32 = 0

    /// Waits for the next task and returns the cursor's line. An error after ten seconds without one.
    tool next_line() -> Result[U32, OverBudget] {
        set last = (wait ide.seq != last within 10s)?
        return ok(ide.line)
    }
}
```

- If the number already differs when the wait begins, it returns at once, so nothing is missed. Without `within` it waits forever.
- A single number is never read half-written. A record might be read half new and half old, so the other side must finish writing the contents before raising the number.

How the other program exposes memory is described in the [membrane guide](../../../membrane/README.md), with examples in Go, C and Python.
