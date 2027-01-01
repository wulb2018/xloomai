# The X Language Manual

[中文](../README.md)

This manual is written for people. It follows the order you would learn things in. By the end you can read X code written by an AI, and write your own.

| Chapter | Covers | Afterwards you can |
|---|---|---|
| [1 Getting started](01-start.md) | What X is, installation, a first program | Compile, run and test a small program |
| [2 Basics](02-basics.md) | Variables, numbers, text, conditions, loops, functions | Write calculations |
| [3 Data](03-data.md) | Records, choices, `match`, lists, maps, methods | Describe your own data |
| [4 When things go wrong](04-errors.md) | `Option`, `Result`, `?`, broken strands | Handle failure |
| [5 Strands](05-strands.md) | Strands, interfaces, tools, state | Put an application together |
| [6 Side effects](06-effects.md) | Undoable, irreversible and paid actions, previews | Read `do`, `fire` and `pay` |
| [7 Waiting and doing things at once](07-concurrency.md) | Waiting, `hold`, `together`, long-running tools | Write timed tasks |
| [8 Testing](08-testing.md) | `test`, fake strands, the virtual clock | Test without a network |
| [9 Networking and models](09-network.md) | Package permissions, HTTP, JSON, keys, web pages | Call a large language model |
| [10 Upgrading without stopping](10-upgrade.md) | Replacing strands, migrating state, self-modifying apps, plugins, controlling other programs | Use what is most distinctive about X |
| [11 Quick reference](11-reference.md) | Commands, keywords, built-in methods, standard library, common errors | Look things up |
| [12 Files and programs](12-files.md) | Using the folders and programs you grant | Build software that works with files |
| [13 Packages and deployment](13-packages.md) | Directories, dependencies, shipping compiled code, running on two machines | Hand your program to others |
| [14 System interfaces](14-system.md) | Who provides windows, terminals, devices and so on | Know what is usable today |

**Short on time?** Chapters 1, 5 and 6 are enough to follow what an AI-written application does.

Two more sources:

- [`skills/x-lang/`](../../../skills/x-lang/SKILL.md): the same material written for language models. Give it to an AI when you ask it to write X.
- [`spec/`](../../../spec/grammar.md): the language specification, which settles every detail. Where the manual and the specification disagree, the specification wins.

**What is still Chinese only.** The messages printed by `x`, `xhost` and `xtest`, most of the `README.md` in the archives, the specification, the skill and most of the linked examples. Where this manual shows such a message, it explains it in English. Error codes such as `X0102` are the same in every language, so you can look them up in [chapter 11](11-reference.md).

**Which version this describes.** The manual follows the latest source. Features that are newer than the 0.1.0-beta.1 download include bitwise operators, ranges and conditions in `match`, `std.bigint`, `std.decimal` and many list and text methods. The full list is at the top of the [changelog](../../../CHANGELOG.md), in Chinese. To use them, [build from source](../../repository.md).

All X code in this manual is checked automatically, so you can copy it as is.

X is licensed under [Apache-2.0 with a runtime library exception](../../../LICENSE). Programs you write in X are yours. You may close the source and sell them.
