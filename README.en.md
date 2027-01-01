# X · A programming language designed for AI agents

[中文](README.md) · [Manual](https://wulb2018.github.io/xloomai/en/) · [Release notes and known limitations](docs/release/0.1.0-beta.1.en.md) · [Changelog (Chinese)](CHANGELOG.md)

> **The first beta is 0.1.0-beta.1.** Download it from [Releases](https://github.com/wulb2018/xloomai/releases), or [build from source](docs/repository.md). Syntax and image format may change during beta. The [manual](docs/manual/en/README.md) is in English. The specification and the tools' messages are currently in Chinese.

AI agents do more than write code. They send mail, edit files, spend money and upgrade themselves. X makes those actions part of the language: **what cannot be undone, what it may cost, and what a person must see first are written in the code and checked by the compiler.**

A program is woven from *strands*. Strands can be woven in, taken out or replaced while the program keeps running. X compiles to machine code. There is no virtual machine.

[Watch the demo: Four changes in one minute](https://youtu.be/3KHOFE8aQCU) (YouTube, 72 seconds). What happens when a timer switches to a countdown 26 seconds into its run?

## Replace part of a running program and keep its state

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

Version 2 adds ten instead. Swap it in while running:

```powershell
xhost build1/counter.Counter.xs --call-json '1.bump={}' --replace 1 build2/counter.Counter.xs --call-json '1.bump={}'
```

```text
1.bump = 1
1.bump = 11
```

If the new version fails to start, the old one stays.

## What makes X different

- **Hot weave, unweave and replace** are part of the language, with state kept or migrated.
- **Undoable actions.** Whatever a strand did with `do` is rolled back in reverse order when it is removed. `x test` checks that the undo is correct.
- **Visible side effects.** `fire` marks what cannot be taken back, `pay` marks what costs money. Both appear in signatures and at every call.
- **Budgets in code:** `pay model.ask(...) within 2000tok, 8s`.
- **Preview before commit.** A tool that returns `Preview` shows its result first and applies it only after approval.
- **Nothing is allowed by default.** Files, network, programs and keys are granted one by one. Apps never see the key itself.
- **Tool schemas for models** are generated from types and doc comments.
- **Shared memory with programs in other languages**, read and written through a declared layout.
- **Fast compiles.** Small programs build in tens of milliseconds. See the [benchmark report against Go (Chinese)](tools/bench/REPORT.md), including where X is slower.

**Please note:** X cannot recall a sent message or refund spent money. It makes such actions explicit, budgeted and paired with a remedy. `.xs` images are native code inside the host process, so only run images you trust.

## X IDE

On Windows, X IDE comes with an agent that writes X. Describe the software you want, by text or voice. It writes the code and tests, tries it out, and delivers a program you can double-click. You choose the model and use your own key. Your conversation, screenshots and files you approve are sent to that provider.

## Get started

```powershell
x new hello
x test hello
x run hello greet name=Ann
```

To let an AI write X, give it [`skills/x-lang/`](skills/x-lang/SKILL.md).

## Feedback

[Issues](https://github.com/wulb2018/xloomai/issues) for bugs and ideas. For security problems see [SECURITY.md](SECURITY.md).

## License

Copyright 2026 The X Language Authors. X is licensed under [Apache-2.0 with a runtime library exception](LICENSE).

- **Programs you write in X are yours.** Close the source, sell them, license them as you like.
- Shipping your program does not require attribution for the parts of X inside it: the standard library, the host `xhost` and the X IDE components.
- Third-party code in those parts keeps its own licenses. The toolchain archives list it, with the texts, in `licenses/`. Please ship that folder with your program.
- If you redistribute X itself, modified or not, follow Apache-2.0: include the license and mark the files you changed.

The text in [LICENSE](LICENSE) is authoritative.

The design of undoable effects and composable strands builds on the Cordis paper, *A Programming Paradigm for Spatiotemporal Composability*.
