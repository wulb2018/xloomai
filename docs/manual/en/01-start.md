# 1. Getting started

## What X is

X is a programming language made for AI applications. It differs from common languages in four ways:

1. **Applications are woven from strands.** A `strand` is an independent part, such as the calendar, the messaging or the model access. While the program runs, you can weave a strand in, take it out or replace it, and the rest keeps working.
2. **What was done can be undone.** When a strand is taken out, its undoable actions (`do`) are rolled back in reverse order. Mail and requests that have gone out cannot be taken back. Those actions are written with `fire`, together with a remedy.
3. **Side effects are out in the open.** Irreversible actions say `fire`. Actions that cost money say `pay` and carry a budget. You can see from the code where the consequences are.
4. **Tool descriptions write themselves.** Tools for language models (`tool`) need no separate schema. The compiler generates it from types and doc comments.

X compiles to machine code. There is no virtual machine. It runs on 64-bit Windows and Linux.

**You decide what it can touch.** A strand cannot freely read files, use the network or start programs. It can only use the folder, address or program you grant it (chapters [9](09-network.md) and [12](12-files.md)).

**What it cannot do yet:** open windows by itself. For a user interface, write a web page, or use the X IDE to make software with windows.

## Installation

X comes as an archive. Unpack it and it is ready. Nothing else needs to be installed:

| System | Archive |
|---|---|
| Windows 10 and 11 (64-bit) | [`x-0.1.0-beta.1-windows-x64.zip`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/x-0.1.0-beta.1-windows-x64.zip) |
| Linux (x86_64, glibc 2.34 or later, such as Ubuntu 22.04 or Debian 12 and newer) | [`x-0.1.0-beta.1-linux-x64.tar.gz`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/x-0.1.0-beta.1-linux-x64.tar.gz) |

1. Unpack it and put the folder somewhere permanent.
2. Add that folder to PATH and reopen the terminal. The `README.md` in the archive explains how.
3. Run `x --version`. If you see a version number, it works.

Download it from [Releases](https://github.com/wulb2018/xloomai/releases). You can also build from source as described in the [repository guide](../../repository.md) (in Chinese).

The programs are not code-signed, so Windows may warn about an unknown publisher the first time. Only download from the address above, and compare the SHA-256 with the one in [`SHA256SUMS`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/SHA256SUMS) before unpacking:

```powershell
Get-FileHash .\x-0.1.0-beta.1-windows-x64.zip
```

After installing, run `x doctor`. It checks that the three programs are built for the same system.

If you would rather describe software in a sentence and have an AI build it, use **X IDE** ([`x-ide-0.1.0-beta.1-windows-x64.zip`](https://github.com/wulb2018/xloomai/releases/download/v0.1.0-beta.1/x-ide-0.1.0-beta.1-windows-x64.zip), Windows only). It already includes X. Its interface is in Chinese for now.

The folder contains three programs that must stay together:

| Program | Purpose |
|---|---|
| `x` | Create, check, format, test, compile and run projects |
| `xhost` | Runs compiled strands |
| `xtest` | Used by `x test` to run tests. You never call it yourself |

Editor plugins are in `editors/`. They add highlighting, completion and error messages as you type. Use `x-lang.vsix` for VS Code and Cursor, and `xlang-intellij.zip` for the paid JetBrains IDEs such as IDEA, GoLand and PyCharm. The archive's `README.md` explains how to install them.

The plugins are also updated separately. The newer version highlights more of the syntax than the one in the archive, so prefer it: [`x-lang-0.1.1.vsix`](https://github.com/wulb2018/xloomai/releases/download/editors-v0.1.1/x-lang-0.1.1.vsix), [`xlang-intellij-0.1.1.zip`](https://github.com/wulb2018/xloomai/releases/download/editors-v0.1.1/xlang-intellij-0.1.1.zip) ([release notes](https://github.com/wulb2018/xloomai/releases/tag/editors-v0.1.1)).

To work on X itself, install [Rust](https://rustup.rs) and run `cargo build --release -p x -p xhost -p xtest` in the source directory. The programs end up in `target/release`.

## A first program

`x new` creates a project that is ready to run:

```powershell
x new hello
```

The `hello` directory contains three files. The text inside them is in Chinese for now, so this chapter shows the same project in English. To follow along, replace the contents of `hello.x` and `hello_test.x` with the versions below.

`x.pack` says that this is a package, with its name and version:

```pack hello/x.pack
pack hello @0.1.0
```

`hello.x` is the program:

```x hello/hello.x
/// Greets people.
strand Hello @1 {
    keep count: I64 = 0

    /// Says hello to someone.
    /// name: the person's name
    tool greet(name: String len 1..=20) -> String {
        set count = count + 1
        return "Hello, \{name}! This is greeting number \{count}."
    }
}
```

`hello_test.x` is the test:

```x hello/hello_test.x
test "remembers how often it greeted" {
    const h = weave Hello
    expect h.greet("Ann") == "Hello, Ann! This is greeting number 1."
    expect h.greet("Ben") == "Hello, Ben! This is greeting number 2."
}
```

Line by line, `hello.x` says:

- `/// Greets people.` is a doc comment. Strands and tools must have one, because models rely on it to decide when to use them.
- `strand Hello @1` is a strand named `Hello`, version 1.
- `keep count: I64 = 0` is the strand's state: an integer that starts at 0.
- `tool greet(...)` is a tool that users and models can call. `name` is text of 1 to 20 characters. Outside that range the tool does not run.
- `set count = ...` changes the state. In X, every modification is written with `set`.
- `"\{name}"` puts a value into the text.

## Test and run

```powershell
x test hello
```

```text
PASS hello/hello_test.x:1 remembers how often it greeted
共 1 个测试：通过 1，失败 0
```

The last line says: 1 test, 1 passed, 0 failed.

Call a tool once:

```powershell
x run hello greet name=Ann
```

```text
Hello, Ann! This is greeting number 1.
```

Without a tool, the program stays open and waits for commands, one per line:

```powershell
x run hello
```

```text
在运行。可以用的工具：
  greet name　Says hello to someone.
写工具的名字和参数就调用，例如 greet name=…。写 exit 退出。
> greet Ann
Hello, Ann! This is greeting number 1.
> greet Ben
Hello, Ben! This is greeting number 2.
> exit
```

The Chinese lines say that the program is running, list the tools you can use, and explain that you type a tool name with its parameters to call it, or `exit` to quit.

After closing, the count starts over. To keep it, add `--state directory` and the data is stored there: `x run hello --state data`.

`x run` compiles again every time. Parameters can be given in three ways: `name=Ann`, just the value `Ann` (in the declared order), or a whole JSON object. Values other than text are written as JSON, such as `tags=["a","b"]`.

To use the compiled program elsewhere, run `x build hello --out build`. Each strand becomes one `.xs` file, which you run with `xhost`. See chapter [13](13-packages.md).

## The everyday routine

```text
write a little → x fmt dir → x check dir → fix what it reports → x test dir → x run dir
```

`x fmt` tidies the code and `x check` finds errors. Every error has a line number and a code, and most say how to fix it. If you slip into another language's habits (`let`, `+=`, `print`), it tells you how X writes it. With `--fix`, it corrects the ones that can be corrected automatically:

```text
hello/hello.x:8:9: 错误 X0102: 修改变量要写 `set`
  提示: 在这一行开头加上 set，例如 set count = count + 1；声明新变量用 const 或 var
```

This one reads: "Error X0102: modifying a variable requires `set`. Hint: add `set` at the start of this line, for example `set count = count + 1`. To declare a new variable, use `const` or `var`." Look up any code in [chapter 11](11-reference.md#common-errors).
