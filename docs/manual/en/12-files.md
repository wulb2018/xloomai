# 12. Files and programs

## A dependency is a folder

An X program cannot open files on your computer at will. A strand states "I need a folder", and you decide which one it gets:

```x
use std.fs

/// A photo album.
strand Album @1 {
    need photos: fs.Folder@1

    /// How many photos there are.
    tool count() -> Result[I64, fs.FsErr] {
        var found = 0
        for e in photos.list("")? {
            if e.extension() == "jpg" {
                set found = found + 1
            }
        }
        return ok(found)
    }

    /// Writes a description into the album.
    /// about: the description
    tool describe(about: String) -> Result[Unit, fs.FsErr] uses fire {
        fire photos.write(path: "about.txt", data: about.bytes())?
            compensate none
        return ok(())
    }
}
```

- `need photos: fs.Folder@1`: `photos` is the folder you grant. Paths in the code start from it, such as `2026/beach.jpg`, and cannot lead outside.
- Until you grant one, this strand waits and its tools are unavailable, while other strands work as usual. Once granted, it is usable at once.
- Writing a file cannot be taken back, so it uses [`fire`](06-effects.md). `remove` moves to the recycle bin and does not delete outright.
- Files whose names start with `.` and links that lead elsewhere are invisible to it.

For two folders, write two `need` lines.

These are the operations. Those marked * change files and need `fire`:

| Call | What it does |
|---|---|
| `list(path)` | Lists what is inside. Empty text means the folder itself |
| `about(path)` | A file's size and modification time |
| `read_text(path)` | Reads text, at most 16 MiB |
| `read(path: p, start: a, len: n)` | Reads a part, at most 4 MiB at a time |
| `write(path: p, data: d)` * | Replaces the whole file, creating it if needed |
| `append(path: p, data: d)` * | Adds to the end |
| `make_folder(path)` * | Creates a folder |
| `rename(path: p, to: q)` * | Moves or renames, never overwriting |
| `remove(path)` * | Moves to the recycle bin |
| `place()`, `can_write()` | Where it is on the computer, and whether it can be changed |

Before overwriting or removing something of the user's, show it first with a [preview](06-effects.md).

## How to grant it

In software made with the IDE, click the button inside it and the system's folder dialog opens. The title and button say whether it wants to view only, or view and change. Your choice is remembered, so you do not pick again next time. Places that hold passwords or system files, and entire drives, are refused even if you pick them.

In a terminal, use an option:

```text
x run album --allow-read album.Album.photos=D:\Photos
```

`--allow-read` permits viewing only, `--allow-write` permits viewing and changing. To the left of the equals sign is `package.Strand.dependency`.

## When you need to know why a file operation failed

To tell "the user only allowed reading" from "the operating system refused", use a host that supports `system.Folder@1`. Granting folders and successful results work the same way. This strand passes the error straight to its caller.

```x
use std.system

/// Views notes.
strand Notes @1 {
    need notes: system.Folder@1

    /// Reads the front page.
    tool home() -> Result[String, system.SystemErr] {
        return notes.read_text("home.txt")
    }
}
```

`x run` and `xhost` both include `system.Folder@1` and the `system.Readers@1` of the next section. Look at `kind` first. A missing file, for example, is `not_found`. For `permission_denied`, an `origin` of `policy` means you should check what was granted, and `os` means you should check system permissions. Only when `raw` is `present` is there an error domain and number to read. Do not guess codes from the message text, and do not append content again just because an error occurred.

Existing projects can keep using `fs.Folder@1`. When you convert an old error with `system.from_fs`, a system code that was not recorded at the time cannot be recovered. See [error fields](14-system.md) and the [runnable example](../../../spec/examples/folder_errors.x).

## Reading on after a file is renamed

To read a file in parts when it might be renamed meanwhile, use `system.Readers@1`. The code below stores the result of the read first and then closes the reader, so closing happens even when reading returned an error.

```x
use std.system

/// Reads the beginning of a file.
strand Header @1 {
    need files: system.Readers@1

    /// Reads at most eight bytes.
    tool first() -> Result[system.ReadChunk, system.SystemErr] {
        resource f = files.open("sample.bin")?
        const part = files.read(id: f, len: 8)
        files.close(f)
        return part
    }
}
```

On success, `data` holds the bytes and `eof` says that this read saw the end of the file. If all eight bytes were read, that may happen to be the end, and only another read can confirm it. The position moves forward only when a read is delivered successfully. `files.position(f)` gives the position, and `files.set_position(id: f, start: 0)` goes back to the beginning. To look at a certain part without moving, see [sampling by position](../../../spec/examples/file_reader.x). Each read is at most 4 MiB. Do not hand the ID to another dependency.

## Declaring a resource in your own interface

Write `resource` after the version number, as in `interface Counters @1 resource`. First declare a distinct type `Ticket` based on I64. Let `open` return `Result[Ticket, String]`, and give every other member a first parameter `id: Ticket`. `close` takes only that parameter and ends the session directly. Do not wrap the ID in returned records or errors. See the [complete example](../../../spec/examples/resource_provider.x).

The caller writes `resource handle = counters.open()?`, borrows it with `counters.current(handle)`, and finally runs `counters.close(handle)` on its own line. The compiler prevents passing this local reference to other dependencies. The provider must still validate the ID and handle cancelled calls.

## Running other programs

`std.process` runs programs you have installed in the same way. The strand says `need git: process.Program@1` and you decide which program `git` is. It can run only that one, and without a command line in between. The program runs with your own permissions, so grant only what you trust.

When you make software with the IDE, the agent asks first whether it may use the program. In a terminal, use an option with the full path:

```text
x run photos --allow-program photos.History.git="C:\Program Files\Git\cmd\git.exe"
```

- Arguments are a list, one per item, so spaces need no special care. When the program itself reports failure, that is a non-zero `code` in the result, not an `err`.
- Each output stream keeps at most 16 MiB. To run in a certain folder, grant that folder to the same strand.
- Environment variables with `KEY`, `TOKEN`, `SECRET` or `PASSWORD` in their names are not passed on.

When the time limit passes or the software closes, programs it started end too. On Windows only `.exe` and `.com` can be granted.

## Telling whether a program started

With a provider that supports `system.Program@1`, you can treat "the program reported failure" and "it never started" separately. This tool only reports the final state, and the program's output stays in the strand.

```x
use std.process
use std.system

/// Checks whether a trusted program's version command works.
strand Version @1 {
    need app: system.Program@1

    /// Runs --version once and reports the exit status, or why the call failed.
    tool status() -> Result[system.ExitStatus, system.ProcessFailure] uses fire {
        const result = fire app.run(process.Call.of(["--version"]))
            compensate none
        const output = result?
        return ok(output.status)
    }
}
```

`ok(exited(137))` means the program exited with 137. `ok(signaled(9))` means signal 9 was observed. You cannot turn the first into the second by subtracting 128. To check that a command succeeded, use `output.is_ok()`, which only accepts exit code 0.

When the call fails, `cause` gives the reason, `phase` the step, and `state` whether it started. With a time limit of zero the program was never started. After a timeout while running, the program may already have written files even though it has been cleaned up, so do not run it again automatically. Older hosts can keep using `process.Program@1`.

All the rules are in [`spec/fs.md`](../../../spec/fs.md), and [`spec/examples/album`](../../../spec/examples/album/main.x) is a larger example.
