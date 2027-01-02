# 11. Quick reference

## Commands

| Command | What it does |
|---|---|
| `x doctor [--json]` | [Checks the installation](../../../spec/support.md). It only reads the target headers of the xhost and xtest in the same directory. It does not run them, so still verify their source and version. On Linux it also checks [required shared libraries and weak references](../../../spec/support.md#3-如何判断现成包能否运行) |
| `x new directory` | Creates a new project |
| `x run directory tool name=value` | Compiles, calls a tool once and prints the result. Without a tool it stays open and takes one command per line. `--yes` agrees to anything that needs approval, `--json` prints the raw result, `--keep-tool "tool name=value"` keeps a tool running, and all the granting options listed below work too. Exit codes: 0 success, 1 failure, 2 wrong command |
| `x run dir -- args...` | Runs a [command-line program](14-system.md#writing-a-command-line-program), a package with `start` in `x.pack`. Everything after `--` goes to it, and it decides the exit code |
| `x check directory` | Checks the code and lists errors and warnings. `--fix` first corrects what can be corrected automatically, then lists the rest |
| `x fmt directory` | Formats the code. `--check` only lists files that are not formatted |
| `x test directory` | Runs tests. `-k text` runs only tests with this text in their name, `--update` updates the snapshots of tool descriptions, `--timeout seconds` changes the time limit per test, `--json` is for scripts |
| `x build directory --out build` | Compiles, one `.xs` per strand. `--locked` leaves `x.lock` alone, `--offline` stays off the network, `--update` picks versions of git packages again |
| `x build directory --exe file` | Makes a standalone program on Windows from a package with `start`. Host permissions are fixed at build time |
| `x native file.x --target target` | Checks layout and resource lifetimes for a [trusted system target](../../../spec/native.md) and prints the sequence of operations. x86_64-unknown-none has no heap by default. `--allocator caller` uses the contract for an external allocator. Nothing is run or granted |
| `x abi declaration.json --target x86_64-pc-windows-msvc` | Computes C layouts. Format 2 also checks ordered function prototypes. `--emit x` generates X records and NativeApi interface declarations, `--emit c-check` generates C11 assertions, `--emit c-header` generates a standalone C11 header. The Linux target is `x86_64-unknown-linux-gnu`. See the [example for both systems](../../../spec/c-abi.md) |
| `x tools directory` | Prints the tool descriptions a model sees |
| `x lsp` | The language server, started by editors |
| `x parse`, `x lower`, `x xir`, `x cases` | Show the syntax tree and intermediate representation, and run test cases. For developing X itself |
| `xhost options strand.xs ... actions` | Runs compiled strands. Granting options go before the strands, actions after them |
| `xhost key set name --to address` | Stores a key that is only ever sent to this address. `key list` lists keys, `key remove` deletes one, `--group name` uses another group |

Common options and actions of `xhost`. Strands are numbered in order, starting from 1:

| Before the strands | What it does |
|---|---|
| `--allow-net host:port` | Allows connecting to an address |
| `--allow-key StrandFullName=name` | Allows a strand to use a key |
| `--key-group name` | Looks for keys in another group |
| `--allow-read StrandFullName.key=folder`, `--allow-write …` | Grants a folder, for viewing only, or for viewing and changing |
| `--allow-program StrandFullName.key=full path of the program` | Grants a program |
| `--allow-reweave directory` | Allows strands to be replaced by new versions from this directory |
| `--allow-insert StrandFullName=directory` | Allows a strand to install plugins from this directory |
| `--allow-manage StrandFullName.key=directory` | Allows a strand to replace the strand it depends on with a new version from this directory |
| `--allow-project StrandFullName.key=project directory` | Allows a strand to change this project's source, and to check, test and compile it |
| `--state directory` | Stores `keep` here and picks it up next time |
| `--versions file` | Records replaced versions and installed plugins, and restores them next time |
| `--listen original=address` | Changes a listening address |
| `--wait-ms milliseconds` | How long to wait for strands to start before calling them |
| `--rpc-loopback` | Tries cross-machine interfaces on this machine, without encryption |
| `--control` | Controlled by another program, with one JSON object per line. See the [host guide](../../../runtime/README.md) |

| After the strands | What it does |
|---|---|
| `--call-json 'number.tool={parameters}'` | Calls a tool |
| `--tools`, `--tools-json` | Lists the tools you can call |
| `--approve draft`, `--discard draft` | Approves or discards a draft by its number |
| `--replace number new.xs` | Replaces a strand with a new version |
| `--keep-tool number.tool` | Keeps a tool running |
| `--remove number` | Takes a strand out |
| `--serve`, `--serve-ms milliseconds` | Keeps running, or runs for a while |
| `--rpc-export number.key=address`, `--rpc-connect number.key=address` | Offers an interface to other machines, or uses one from another machine. See [chapter 13](13-packages.md) |

## Keywords

These words have special meanings and cannot be used as names:

| Used for | Keywords |
|---|---|
| Definitions | `const` `var` `set` `fn` `record` `choice` `distinct` `interface` `strand` `membrane` `pub` `use` `as` |
| Control flow | `if` `else` `for` `in` `while` `break` `continue` `return` `match` |
| Logic | `and` `or` `not` `true` `false` |
| Strands | `need` `give` `optional` `keep` `migrate` `from` `weave` `unweave` `reweave` `during` `provide` `tool` `self` `view` |
| Side effects | `act` `forward` `backward` `do` `undo` `commutes` `fire` `compensate` `after` `pay` `within` `uses` `trial` `require` `otherwise` `draft` `apply` |
| Concurrency | `wait` `hold` `together` |
| Tests | `test` `expect` |

## Operators

| Form | Meaning |
|---|---|
| `+` `-` | Add, subtract. `+` does not work on text |
| `*` `/` `%` | Multiply, divide, remainder. Mixing with addition or subtraction needs parentheses |
| `&` `\|` `^` `~` `<<` `>>` | Bitwise and, or, exclusive or, not, shift left, shift right. Mixing them needs parentheses |
| `==` `!=` `<` `<=` `>` `>=` | Compare. Comparisons cannot be chained |
| `and` `or` `not` | Logic. Mixing `and` with `or` needs parentheses |
| `x?` | Passes a failure on |
| `const a = x else { ... }` | Leaves when the value is missing or failed. For a `Result` you can write `else \|e\|` |
| `membrane.field <~ value` | Overlays a value, restored when the strand is taken out |
| `0..10`, `1..=10` | Ranges, without and with the last number |

Patterns in `match`:

| Form | Matches |
|---|---|
| `_`, `name` | Anything. The second gives it a name |
| `3`, `"yes"`, `'x'`, `true` | That one value |
| `1..10`, `'a'..='z'` | A range of integers or characters |
| `some(v)`, `circle(r)` | One case of a choice and its data |
| `Point { x: 0, y, .. }` | The fields of a record. `..` ignores the others |
| `[a, b]`, `[first, ..rest]` | The items of a list. `..` stands for the rest |
| `a \| b` | Any one of them |
| `pattern if condition` | When the condition is true as well |

## Predefined functions

| Form | What it does |
|---|---|
| `log(text)` | Writes to the log |
| `fail(reason)` | Breaks the strand, for bugs in the program |
| `copy(value)` | Makes a copy, for storing into state |
| `some(x)`, `none`, `ok(x)`, `err(e)` | Create an `Option` or `Result` |
| `widen(x)`, `narrow[Type](x)` | Convert numbers |
| `wrap_to[Type](x)` | Keeps only the low bits of an integer |
| `round(x)`, `floor(x)`, `ceil(x)`, `trunc(x)` | Turn a decimal into an integer, as a `Result` |

## Built-in methods

Those marked * modify the value itself.

| Type | Methods |
|---|---|
| Integers | `pow` `abs` `checked_add` `checked_sub` `checked_mul` `wrapping_add` `wrapping_sub` `wrapping_mul` `count_ones` `leading_zeros` `trailing_zeros` `rotate_left` `rotate_right` |
| Lists | `len` `is_empty` `get` `first` `last` `contains` `map` `flat_map` `filter` `filter_map` `partition` `any` `all` `find` `position` `count` `take` `skip` `slice` `chunks` `windows` `unique` `enumerate` `binary_search` `reversed` `sorted` `sorted_by` `sorted_with` `min` `max` `min_by` `max_by` `sum` `group_by` `fold` `push`* `pop`* `insert`* `remove`* `extend`* `swap`* `clear`* |
| Maps | `len` `is_empty` `get` `contains` `keys` `values` `entries` `map_values` `insert`* `update`* `remove`* `clear`* |
| Text | `len` (in bytes) `is_empty` `chars` `bytes` `split` `contains` `starts_with` `ends_with` `trim` `trim_start` `trim_end` `upper` `lower` |
| Bytes | `len` `is_empty` `get` `slice` `find` `list`. Create them with `Bytes.of(list)`, `Bytes.join(parts)` or `text.bytes()` |
| `Option` | `is_some` `is_none` `unwrap_or` `map` `and_then` `ok_or` |
| `Result` | `is_ok` `is_err` `unwrap_or` `map` `and_then` `map_err` `ok` `err` |

`set m[k] = v` adds or replaces an entry. Reading `m[k]` requires the key to exist. Use `m.get(k)` if it might be absent. You can change an existing value in place, as in `lists[name].push(3)`. For nested assignments, only the final key can be new. `update` applies the function to the old value or to `start` if the key is missing.

## Standard library

Write `use std.name` before using a module.

| Module | Contents |
|---|---|
| `std.math` | `pi` `e` `sqrt` `pow` `exp` `ln` `log10` `sin` `cos` `tan` `atan2` `abs` `min` `max` `clamp` `round_to` `floor_to` `ceil_to` `trunc_to` `is_nan` `is_infinite` `to_bits` `from_bits` and the integer limits `min_i8` `max_i8` `max_u8` `min_i16` `max_i16` `max_u16` `min_i32` `max_i32` `max_u32` `min_i64` `max_i64` `max_u64` |
| `std.bigint` | Integers of any size: `of` `parse`. `BigInt` has `add` `sub` `mul` `div` `rem` `div_rem` `neg` `abs` `pow` `pow_mod` `gcd` `compare` `is_zero` `to_i64` `text` |
| `std.decimal` | Exact decimals, for money: `of` `parse` `of_float` `make`. `Decimal` has `add` `sub` `mul` `div` `round` `round_even` `trunc` `neg` `abs` `compare` `is_zero` `is_negative` `to_i64` `to_float` `text` `fixed` |
| `std.text` | `join` `repeat` `replace` `find` `rfind` `split_once` `strip_prefix` `strip_suffix` `lines` `words` `wrap_lines` `slice` `title` `reverse` `from_chars` `parse_int` `parse_float` `parse_base` `to_base` `hex` `code` `from_code` `decode` `decode_lossy` `fixed` `thousands` `pad_left` `pad_right` `is_letter` `is_digit` `is_space` `is_upper` `is_lower` `graphemes` `nfc` `nfd` `nfkc` `nfkd` |
| `std.collections` | `pair` `to_map` `range` `sum` `zip` `concat`; the records `Indexed`, `Entry` and `Partition` returned by `enumerate`, `entries` and `partition` |
| `std.time` | `now` `since` `unix_ms` `monotonic` `from_ns` `to_ns` `deadline` |
| `std.date` | `now` `of` `from_instant` `parse` `parse_as` `parse_instant` `iso` `days_in_month`. Time zones: `Zone`. Dates: `DateTime` with `format` `at` `weekday` `add_days` `add_months` `add` `days_until` `is_before` `to_instant` |
| `std.random` | `seeded` `system_seed`. The generator `Random` has `int` `float` `pick` `shuffle` |
| `std.encode` | `base64` `base64_url` `from_base64` `hex` `from_hex` `percent` `from_percent` |
| `std.hash` | `sha256` `hmac_sha256` |
| `std.args` | Reads command-line arguments and writes the help: `flag` `value` `number` `input` `command` |
| `std.cli` | The terminal `Terminal`, color with `paint` and `Style`, progress with `bar` and `progress`, tables with `table`, display width with `cells` |
| `std.csv` | `parse` `parse_table` `write` `write_table` |
| `std.io` | `cursor` creates an in-memory `Cursor`, positioned with `SeekFrom`, with errors of type `IoErr`. `buffer` creates a bounded `Buffer`, with errors of type `BufferErr`. For reading, seeking, and sending and receiving bytes in pieces |
| `std.ipc` | Local messages and shared mappings. `frame_length` tells how long a message is. See the [interface description](../../../spec/std.md#23stdipc) |
| `std.release` | `locate` finds the tools for a target, and an [offline manifest](../../../spec/std.md#30stdrelease) limits dependencies and budgets. For single-file applications, `member_path` checks paths, `member` generates member records, `checksum` verifies blocks and `trailer` generates the end of the manifest. See [building for both systems](../../../ide/desktop/bundle/README.md) |
| `std.slots` | [Two-slot application upgrades](../../../spec/std.md#31stdslots) and an [installer example](../../../spec/examples/installer.x) |
| `std.admin` | [System administration](../../../spec/std.md#32stdadmin) and a [resource viewer](../../../spec/examples/service_monitor.x) |
| `std.devices` | [Devices and power](../../../spec/std.md#33stddevices) and a [peripherals example](../../../spec/examples/peripherals.x) |
| `std.graphics` | [Graphics and compute](../../../spec/std.md#34stdgraphics) and a [globe scene](../../../spec/examples/orbit.x) |
| `std.media` | [Media interfaces](../../../spec/std.md#29stdmedia), a [single-page preview](../../../spec/examples/viewer.x) and a [standalone PDF reader](../../../spec/examples/read_pdf.x). Once the caller has approved a path, build the request with `PdfRequest.command()`, run a trusted decoder, and check the result with `read_output` of the original request |
| `std.voice` | `select` picks a device, `usable` checks a recording, `begin` starts a [dictation policy](../../../spec/std.md#28stdvoice). See the [dictation example](../../../spec/examples/dictation.x) |
| `std.vault` | [Identities and credentials](../../../spec/std.md#27stdvault): restricted references, controlled changes and recovery decisions. See the [profile example](../../../spec/examples/profile.x) |
| `std.web` | `connect` opens a channel only for the main document of a local application. See the [two-window notes](../../../spec/examples/pages/pages.x) and the [message contract](../../../spec/std.md#26stdweb) |
| `std.gui` | `editor` creates independent editing state. Native controls, themes, selections and input across windows. See the [two-window example](../../../spec/examples/notebook.x) and the [event rules](../../../spec/std.md#25stdgui) |
| `std.jobs` | Single-instance jobs, recovery and making up for missed runs. See the [scheduling rules](../../../spec/std.md#24stdjobs) |
| `std.os` | `wide` creates a Windows `OsString`. `strict` converts to text strictly, `display` is for showing, `path` takes components and `relative_to` makes a path relative. `parent`, `file_name`, `file_stem`, `extension` and `join` return the original value if there is one. `join_paths` and `split_paths` handle path lists in the platform's style, with `PathListError` when joining fails. `Environment` reads only a granted snapshot. See [section 19](../../../spec/std.md#19stdos) |
| `std.window` | `begin` creates a `View` from a `WindowId` and a `Size`. `receive` handles input and `TextFrame` limits a read-only preview. Real windows depend on `Desktop`. See the [window rules](../../../spec/std.md#20stdwindow) |
| `std.system` | `Folder` returns file errors as `SystemErr`. `Readers` reads a `ReadChunk` using a `ReaderId`. `Program` reports `ProcessOutput` and `ProcessFailure` separately. Convert existing errors with `from_cursor`, `from_buffer`, `from_fs` and `from_process`. `Events` selects messages through `ChannelId`, `GroupId` and `WaitId`, and collects one `WaitEnd`. See the [rules and example](../../../spec/std.md#185events1). `remaining_bytes` computes a known difference, `wait_for_ready` suggests waiting, and `confirmed_not_started` checks for a failed start. None of the three retries |
| `std.json` | `decode` `decode_strict` `encode` `pretty` `parse` `get` `to_value` `from_value` |
| `std.net` | `Http` `Handler` `Request` `Response` `default_timeout`. Reading as it arrives: `Live` `Opened` `EventReader` `Event`. WebSocket: `Socket` `Message` |
| `std.testing` | `call_json` `remove`, and the fakes `FakeFolder` `FakeSystemFolder` `FakeProgram` `FakeSystemProgram` `FakeHttp` `FakeLive` `FakeEvents` `FakeTerminal` |
| `std.upgrade` | `Refused` `last_failure` `inserted` |
| `std.project` | `Project` `Change` `has_errors` |
| `std.fs` | `Folder` `Entry` `FsErr` `join` |
| `std.process` | `Program` `Call` `Output` `ProcessErr` |

`std.fs` and `std.process` use folders and programs the user has granted. See [Files and programs](12-files.md).

Some of these modules come with interfaces, such as windows, terminals and devices. `x run` does not include all of them. [Chapter 14](14-system.md) lists which work directly. The ordinary functions in every module always work.

```x
use std.json
use std.math
use std.text
use std.time

/// A person.
record Person {
    name: String
    age: Option[I64]
}

fn demo() -> String {
    const names = text.join(parts: ["Ann", "Ben"], sep: ", ")
    const longer = text.replace(s: names, old: "Ann", new: "Carol")
    const n = math.max(a: 3, b: 8)
    const started = time.now()
    const spent = time.since(started)
    const body = json.encode(Person { name: names, age: some(n) })
    const back = json.decode[Person](body)
    return "\{longer} \{spent} \{body} \{back.is_ok()}"
}
```

Dates and amounts are often written like this:

```x
use std.date
use std.text

fn receipt(price: F64) -> String {
    const today = date.now(date.Zone.local)
    const due = today.add_days(30).format("YYYY-MM-DD")
    const money = text.thousands(text.fixed(x: price, digits: 2))
    return "Please pay \{money} dollars by \{due}"
}
```

Drawing lots and reading a table:

```x
use std.csv
use std.random

/// Picks someone from a list. The list is the content of a CSV file with a column called "name".
fn draw(file: String) -> Result[String, csv.CsvErr] {
    var r = random.seeded(random.system_seed())
    const people = csv.parse_table(file)?
    const names = people.map(|p| p.get("name").unwrap_or(""))
    return ok(r.pick(names).unwrap_or("The list is empty"))
}
```

The same seed always gives the same result. The code above uses a seed from the system, so it differs every time. In tests, the system's seed is fixed.

If the last four bytes of some binary data hold an ID, you can seek backwards from the end and then read exactly four bytes:

```x
use std.io

fn trailer(data: Bytes) -> Result[Bytes, io.IoErr] {
    var r = io.cursor(data)
    r.seek(io.SeekFrom.end(-4))?
    return r.read_exact(4)
}
```

`r.position` starts at 0 and counts bytes. With fewer than four bytes of input, the seek above fails. `read` may return less than asked. `read_exact` returns an error if it cannot read everything, and keeps the position. A cursor only works on bytes you already have. Opening a file still requires a granted folder.

When data arrives in several pieces, `io.buffer` holds what has not been read yet. This takes the first line from two pieces, even if the newline or a multi-byte character is split between them:

```x
use std.io

fn first_line(a: Bytes, b: Bytes) -> Result[Option[String], io.BufferErr] {
    var input = io.buffer(4096)?
    input.write_all(a)?
    input.write_all(b)?
    input.finish()
    return input.read_line()
}
```

Here the two pieces may total at most 4096 bytes. For data that keeps arriving, you can write and read in turns. `write` returns how much was actually written, so retry only the rest. `write_all` writes everything or changes nothing. Reading `would_block` means more input is needed. Call `finish` once you know the input has ended. An empty line gives `some("")`, and only an ended, fully read input gives `none`. For a complete example, see [reading in pieces](../../../spec/examples/byte_stream.x).

The parameters and details of every function are in the [standard library chapter of the specification](../../../spec/std.md).

## Common errors

| Code | Meaning | How to fix it |
|---|---|---|
| X0001 | Chinese punctuation in the code | Use ASCII punctuation |
| X0012 | Braces and indentation do not match | Look at the line it names. Usually a `}` is missing |
| X0020 | Syntax error | Often two things on one line, or a keyword used as a name |
| X0102 | A modification without `set` | Add `set` |
| X0170 | No such name | Check the spelling. Names from another module need `use` first |
| X0173 | Name already in use | Choose another name |
| X0174 | Defined but never used | Delete it |
| X0201 | Parameter names missing | Write `f(a: 1, b: 2)` |
| X0301 | Mixed operators | Add parentheses |
| X0321 | The number does not fit this type | Use a larger type |
| X0310 | `match` misses a case | Add it, or add `_ =>` |
| X0312 | A line in `match` can never be reached (warning) | Delete it, or move it above the more general one |
| X0313 | The two sides of `\|` bind different names | Make them the same, with `_` for what you do not use |
| X0314 | A pattern leaves out fields, or a range is empty | End with `..`. Write the smaller end first |
| X0320 | Wrong type | See what it needs and what you wrote |
| X0353 | A possible failure is not handled | Use `?`, `match` or `else` |
| X0411 | An irreversible action without `fire` | Write `fire ... compensate ...` |
| X0420, X0421 | A paid action without `pay` or `within` | Write `pay ... within 2000tok, 8s` |
| X0440 | An undoable action without `do` | Write `do` |
| X0441 | The signature does not state its consequences | Add `uses fire`, `uses pay` or `uses reweave` |
| X0442 | Actions with consequences are not allowed here | Move it into a tool, see [chapter 6](06-effects.md) |
| X0450 | An interface function is missing or has a different signature | Copy it from the interface |
| X0460 | An old value is used after waiting (warning) | Read it again after the wait |
| X0151 | A package is missing or has the wrong version | For packages on git, run `x build` once |
| X0409 | A tool's parameter or result has no JSON form | Remove interfaces, `json.Value` and `Option[Option[T]]` |
| X0480 | No permission to use the network | Write `allow net` in `x.pack` |
| X0710 | Stored into state without `copy` | Write `copy(...)` |
| X0713 | A `resource` comes from the wrong source or is unpacked wrongly | Get it directly from `files.open(path)?`, `live.open(req)?`, `fire live.open_send(req)?` or `fire feed.connect(req)?` |
| X0714 | A connection was given to another dependency or used as an ordinary value | Pass the ID directly to the original dependency, and store only plain data taken from it |
| X0715 | The resource may already be closed | Read before closing. Check branches and the next round of loops |
| X0716 | A member of a resource interface does not meet the requirements | Compare open, close and the first parameter id with the [custom resource example](../../../spec/examples/resource_provider.x) |
| X0901 | Doc comment missing | Write `/// ...` on the line above |

All codes are listed in the [diagnostics reference](../../../spec/diagnostics.md).
