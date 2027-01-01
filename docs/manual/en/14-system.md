# 14. System interfaces

The standard library has many interfaces to the operating system: windows, terminals, devices, credentials and more. **That an interface is in the standard library does not mean `x run` can provide it.** Check the tables below before using one.

## Who provides them

In a terminal, `x run` and `xhost` include these. Grant them and they work:

| Interface | What it does | How to grant it |
|---|---|---|
| `net.Http`, `net.Live`, `net.Socket` | Networking | `allow net` in `x.pack`, and `--allow-net` when starting |
| `net.Handler` | Serves web pages (your strand `give`s it) | `listen` in `x.pack` |
| `fs.Folder`, `system.Folder` | Reads and writes a folder | `--allow-read`, `--allow-write` |
| `system.Readers` | Opens a file and reads it in parts | `--allow-read` |
| `process.Program`, `system.Program` | Runs a program | `--allow-program` |
| `project.Project` | Changes source, tests, compiles | `--allow-project` |
| `cli.Terminal`, `system.Console` | Input and output of a command-line program | Only for packages with `start`: the root package has it, dependencies need `--allow-console` |
| `os.Environment` | Reads environment variables, arguments and the current directory | `--allow-env strand.key=NAME,NAME`, which grants only the variables you list |
| `os.Files`, `os.Directory` | Read and write files in parts, walk folders | `--allow-read`, `--allow-write` |
| `os.Changes` | Tells you when something in a folder changes | `--allow-read` |
| `os.Sessions` | Runs a program and reads and writes it while it runs | `--allow-program` |
| `system.Clock`, `system.Events` | A monotonic clock, and waiting for one of several things | Always available |

`x run` and `xhost` do **not** include the following. Running them directly reports `missing dependency`. A program that embeds the X runtime has to provide them:

| Module | Interfaces |
|---|---|
| `std.net` | `Resolver`, `Listener`, `Tcp`, `Udp`, `Server` |
| User interface | `window.Desktop`, `gui.Native`, `web.Browser`, `graphics.Graphics`, `graphics.Compute` |
| Sound and media | `voice.Audio`, `voice.Speech`, `voice.Input`, `media.Media`, `media.Output` |
| Others | `jobs.Supervisor`, `ipc.Links`, `ipc.Views`, several in `devices`, `vault` and `admin`, `slots.Launcher` |

A few things do not work yet and return `permission_denied`: deleting files for good, creating links and changing permissions with `os.Directory` (moving to the recycle bin works), setting environment variables for a program in `os.Sessions`, and `directory` and `version` of `os.Environment`. `system.Clock` has no time zone table, so `zone` always returns `not_found`. Convert time zones with [`std.date`](11-reference.md).

For software with windows and an icon that opens with a double-click, use the X IDE. You do not need to connect these interfaces yourself.

Two things work today:

- **The ordinary functions in these modules work anywhere**, with no provider, for example to compute schedules, take paths apart or check manifests.
- **You can provide the interfaces yourself.** Write a strand that `give`s one. Fake strands in tests do exactly that.

## An example that needs no provider

Something runs once a minute and the computer slept for a few minutes. Which run should be made up for after waking?

```x
use std.jobs
use std.os

/// Which run to do after waking. Once a minute, making up only for the most recent one.
/// done: the last run completed, or -1 if there was none
fn next_run(now_ms: I64, done: I64) -> Option[jobs.Batch] {
    const every_minute = jobs.Schedule {
        origin_ms: 0,
        interval_ms: 60_000,
        policy: jobs.Missed.latest,
    }
    return every_minute.due(now_ms: now_ms, through: done)
}

/// The file name in a Windows path, without its extension.
fn title(path: String) -> String {
    const raw = os.wide(path)
    return raw.file_stem().unwrap_or(raw).display()
}
```

`Batch.slots` holds the numbers of the runs to do. Store `Batch.through` only after all of them are done. `Missed` has three forms: `latest` makes up only for the most recent run, `skip` for none, and `bounded(n)` starts from the earliest and makes up for at most n at a time.

## What errors look like: `SystemErr`

When an interface in `system` fails, you get a `system.SystemErr`, which says more than a line of text could:

| Field | Tells you |
|---|---|
| `kind` | The class of error: `not_found`, `permission_denied`, `busy`, `timed_out` and so on |
| `origin` | Who reported it: `os` is the operating system, `policy` means you did not grant it |
| `raw` | The system's error code. `absent` means there was none, `not_recorded` means it was not noted at the time. Neither is 0 |
| `progress` | How many bytes were requested and how many completed |
| `outcome_known` | Whether it is known if the action took effect |
| `retry` | Whether to try again: `no`, `when_ready` (once the situation changes), `unknown` |

When you do not know whether something took effect, do not automatically write it again.

Existing errors can be converted with `from_cursor`, `from_buffer`, `from_fs` and `from_process`:

```x
use std.io
use std.system

fn read_tag(data: Bytes) -> Result[Bytes, system.SystemErr] {
    var input = io.cursor(data)
    const tag = input.read_exact(4) else |error| {
        return err(system.from_cursor(operation: "header.tag", error: error))
    }
    return ok(tag)
}
```

Given two bytes, `kind` is `unexpected_eof`, and `progress` notes that 4 were wanted and 0 completed. Use a fixed short name for the operation, without paths or contents. For a runnable example, see [parsing a message header](../../../spec/examples/system_errors.x).

Three more methods help you decide, and none of them retries for you. `remaining_bytes` computes how many bytes are still missing, `wait_for_ready` says whether to wait, and `confirmed_not_started` says whether a program definitely did not start.

## Writing a command-line program

An ordinary command-line program is one strand. In `x.pack`, `start` names the tool it begins with:

```pack count/x.pack
pack count @0.1.0
/// Counts the lines on standard input.
start Main.main
```

```x count/count.x
use std.cli

/// Counts the lines on standard input.
strand Main @1 {
    need term: cli.Terminal@1

    /// The program starts here.
    /// argv: the command-line arguments
    tool main(argv: List[String]) -> I64 {
        var lines = 0
        while true {
            const line = term.read_line() else {
                break
            }
            if not line.is_empty() {
                set lines = lines + 1
            }
        }
        term.print("\{lines}\n")
        return 0
    }
}
```

`x run count` runs it. `x run count -- args...` passes everything after `--` to it unchanged, and options for the host go before `--`. Standard input and output belong to the program, so it works in a pipe.

The first tool takes exactly one `List[String]`. With no return type the exit code is 0. An `I64` is the exit code. For a `Result`, an `err` is written to standard error and the exit code is 1. Ctrl-C removes every strand before the program exits. In a package with `start` you can still call a single tool with `x run count tool name=value`.

Read and write the terminal with `cli.Terminal`. Strands in the root package have it right away. Those in dependencies need `--allow-console strand.key`. A package without `start` cannot have the terminal, because `x run` reads commands from it. Output to a pipe or a file is buffered, and is sent before waiting for new input and when the program ends. In tests, `testing.FakeTerminal` takes its place. [examples/pick](../../../examples/pick/README.md) is a complete program that picks the lines of standard input that contain a text (its notes are in Chinese).

## Command-line arguments and terminal text

`std.args` reads command-line arguments and writes the help for you. `std.cli` adds color, draws progress bars and lines up tables. Both only work on text, so you can use them anywhere:

```x
use std.args
use std.cli

/// argv: the command-line arguments. Returns the line to show.
fn greet(argv: List[String], is_terminal: Bool) -> Result[String, args.Stop] {
    const c = args.command(name: "greet", about: "Says hello.", args: [
        args.flag(name: "loud", about: "In bold.").short('l'),
        args.number(name: "times", about: "How many times.").default("1"),
        args.input(name: "name", about: "Who to greet.").required(),
    ])
    const got = c.parse(argv)?
    const name = got.get("name").unwrap_or("")
    var out = "Hello, \{name}!"
    if got.has("loud") {
        set out = cli.paint(s: out, style: cli.Style.bold, on: is_terminal)
    }
    const times = got.number("times").unwrap_or(1)
    return ok("\{out} x\{times}\n")
}
```

- `greet --times 3 -l Ann` and `greet Ann --times=3` both work. A mistake or `--help` gives `err(args.Stop)`: show its `message` and exit with its `code`.
- `args.value` is an option followed by text, `many()` lets it repeat, and `with([...])` adds subcommands. The full list is in [section 37 of the specification](../../../spec/std.md#37stdargs).
- `cli.bar(done: 52, total: 100, width: 10)` is `[=====>    ]  52%`. `cli.table(rows)` lines up columns and counts a Chinese character as two cells.

## Terminals and time

`system.Console` reads and writes standard input and output. `info` says whether a stream is a terminal, a file or a pipe. Read passwords with `InputMode.hidden`, which only works on a terminal. `read`, `write` and `flush` need `fire`.

Do not measure timeouts with the wall clock, because users change it. Use `deadline` and `remaining` from `std.time`, with moments from `time.monotonic()` or from `tick` of `system.Clock`.

`Clock.zone` gives you time zone rules as a `date.ZoneTable`. `offset_at` tells the offset at a given moment, and `resolve` turns a local time into a moment. When daylight saving time changes, some local times do not exist (`skipped`) and some occur twice (`repeated`). Handle both.

## More file operations

Use `std.fs` whenever it is enough. Turn to `std.os` only in these cases:

- **File names that are not proper text.** `OsString` keeps the name exactly as the system gave it. `strict` converts it to text, or gives `none` if that is impossible, and `display` is only for showing to people. Take names apart with `path`, `parent`, `file_name`, `file_stem` and `extension`, put them together with `join` and `join_paths`, and compare locations with `relative_to` and `strip_prefix`. All of these only work on text and do not imply permission to access anything.
- **Locking files, or guaranteeing complete writes.** Opening with `os.Files` gives a `FileId`, which supports whole-file locks with `try_lock` and writing through to disk with `sync`. Write a temporary file first and `publish` it when complete, so that nobody sees a half-written file.
- **Links, permissions and the recycle bin.** Use `os.Directory`.
- **Finding out what changed in a folder.** `os.Changes` first gives a `Listing` and then a series of `Hint`s. Pass each hint to `decide` of `Pending`, which tells you to wait, to scan again, or that there is a conflict. Compare two listings with `compare`. If a listing is incomplete, a missing file does not mean it was deleted.

## Programs that stay open

`process.Program` runs once and ends. For a conversation with a program, use `os.Sessions`: `open` starts it, `write` sends to it, `read` reads what it says, `close_input` tells it you are finished, `join` waits for it to end, `stop` stops it, and finally `close`.

When `join` returns `none`, the program has not ended yet. It only means this wait ran out. The process ID is for information and cannot be used to control other programs.

## Between programs on one machine

`ipc.Links` passes messages of at most 4 MiB each. `ipc.Views` shares a block of memory, opened either for reading or for writing. Permission can only be narrowed later, never widened. The host verifies who the other side is. Do not rely on an ID the other side reports about itself.

To control programs written in Go, C or Python through shared memory, a membrane is simpler. See [chapter 10](10-upgrade.md).

## Lower-level networking

`net.Http`, `Live` and `Socket` are usually enough. `std.net` also has `Resolver` (looks up addresses), `Listener` and `Tcp`, `Udp`, and `Server` (answers requests in parts). They need `allow net` in `x.pack` as well, and the host must grant each one.

## The remaining modules

Each module has an example you can check. Following it is the fastest way in:

| Module | What it does | Example |
|---|---|---|
| `std.window`, `std.gui` | Windows, buttons, text editing | [Two-window notes](../../../spec/examples/notebook.x) |
| `std.web` | User interfaces made of web pages, verifying who sent a message | [Web notes](../../../spec/examples/pages/pages.x) |
| `std.graphics` | Drawing, and computing on the graphics card | [Globe scene](../../../spec/examples/orbit.x) |
| `std.voice` | Recording, dictation, hotkeys | [Dictation](../../../spec/examples/dictation.x) |
| `std.media` | Images, PDF, printing, screenshots | [Reading a PDF](../../../spec/examples/read_pdf.x) |
| `std.devices` | Devices, serial ports, cameras, printers | [Peripherals](../../../spec/examples/peripherals.x) |
| `std.vault` | Identities and credentials held by the system | [Connection profile](../../../spec/examples/profile.x) |
| `std.jobs` | Running a job only once, resuming it, making up for missed runs | [Recovery plan](../../../spec/examples/planner.x) |
| `std.slots`, `std.release` | Upgrading installed software, checking release manifests | [Installer](../../../spec/examples/installer.x) |
| `std.admin` | Viewing system resources, maintenance with receipts | [Resource viewer](../../../spec/examples/service_monitor.x) |

The precise rules for each interface are in the [standard library chapter of the specification](../../../spec/std.md).

## Calling libraries written in C

From a JSON declaration, `x abi` computes the layout of C structures and generates the matching X records, C checking code or a header:

```powershell
x abi record.json --target x86_64-pc-windows-msvc --emit x
```

With `--bind request.json library.json`, it checks the library's digest, target and permissions offline and produces a plan. It does not load the library, and the plan does not grant anything. The format is described in [`spec/c-abi.md`](../../../spec/c-abi.md).
