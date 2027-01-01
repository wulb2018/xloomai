# X 语言规范 · 单元测试

版本：v0.1 草案（2026-12-21，排期 T4）。第 7 节的测试单元和第 8 节的测试宿主已按 Codex 的评审定稿（[需求单 022 回单](../../coord/022-claude-to-codex-t4-test-host.reply.md)），测试宿主由 Codex 实现。

依据：讨论 001 的决定（[summary.md](../../design/discuss/001-agent-std-and-tests/summary.md)）：不加场景语法，用普通 `test` 加辅助函数（D2）；时钟由宿主提供，测试里是虚拟时钟（D4）。

X 的测试有两种：

- **普通的测试**：调用函数，用 `expect` 检查结果，和别的语言一样；
- **织入线的测试**：在测试里织入被测的线和假的提供方，像宿主和模型那样调用它的工具和接口，最后全部拆出。

两种都写在 `_test.x` 文件的 `test` 块里，用 `x test` 运行。测试默认**离线、确定**：碰不到真的文件、网络、模型和时钟。

---

## 1　测试文件与测试块

文法见 grammar.md 5.11、6.2，模块见 modules.md：

- 文件名以 `_test.x` 结尾的是测试文件，和同目录的普通文件属于同一个模块，能用模块里不是 `pub` 的名字；`x build` 不编译测试文件。
- `test "说明" { ... }` 只能写在测试文件的顶层（X0026）；`expect 条件` 只能写在 `test` 块里（X0027），条件不成立时这个测试失败并停止。
- 测试文件里可以写记录、函数、线等普通声明，只给测试用。**假的提供方就是测试文件里的普通线**（第 3 节），也可以有工具，测试用它们摆弄假的外界，例如“接下来两次连不上”。这些工具不进工具说明的快照。
- 测试体按会等待的函数处理：可以 `wait`、调用接口成员，W1 的规则照常适用。

```x
// shapes/area_test.x
test "圆的面积" {
    const a = area(Shape.circle(radius: 2.0))
    expect a > 12.56 and a < 12.57
}
```

## 2　`expect` 失败时显示的值

`expect` 失败时，`x test` 显示位置、条件的源码，以及条件里**参与比较的值**：

```
FAIL shapes/area_test.x:2 圆的面积
  expect a > 12.56 and a < 12.57  （shapes/area_test.x:4:5）
    a = 12.5
```

显示哪些值：

- 条件是 `a and b`（顶层的 `and`，可以连写）：等于先 `expect a` 再 `expect b`，哪一项不成立就按哪一项显示；
- 条件是比较（`==`、`!=`、`<`、`<=`、`>`、`>=`）：显示两边；
- 条件是 `a or b`（可以连写）：显示各项里本身是比较的那些的两边；
- 条件是 `not a`，`a` 本身是比较：显示它的两边；
- 字面量、常量不显示；同一段源码只显示一次；
- 别的写法（例如 `xs.contains(3)`、`not (a or b)`、`(a and b) or c` 里的 `a and b`）：只显示源码。

按这个规则，要显示的值在条件不成立时一定都算过了；每个值只算一次，不会为了显示再算。

值按 [agent.md](agent.md) 第 2 节的 JSON 编码显示（字符串带引号，记录显示各个字段）。不能编码的类型（函数等，X0409 的那些）显示 `（不能显示）`。

这些值只在条件不成立时才交给宿主，成立时没有额外开销。

## 3　在测试里织入线

### 3.1　`weave 线`

测试体里，`weave 线名` 织入一根线，结果是这根线的**句柄**：

```x
// counter/counter_test.x
/// 假的存储：放在内存里。
strand FakeStore @1 {
    give store: Store@1
    var data: I64 = 0

    weave {
        provide store = self
    }

    fn get() -> I64 {
        return data
    }

    act put(v: I64) {
        forward {
            set data = v
        }
        backward {
        }
    }
}

test "加一以后能读到" {
    weave FakeStore
    const c = weave Counter
    c.bump(by: 3)
    expect c.count.value() == 3
}
```

- `weave` 只能写在 `test` 块里（X0030）。后面是一根线的名字，可以是别的模块里的线（`counter.Counter`），不能是泛型的；不是线时报 X0470。
- 按写的顺序织入。被测的线 `need` 的接口，由同一个测试里织入的、`give` 了这个接口的线提供，和正式运行时一样，键的名字、接口、版本都相同才配对。所以**先织入假的提供方**，再织入被测的线；反过来写，就是"提供方晚到"的情况：`weave` 不等，马上返回一个**没有激活**的句柄，等提供方织入以后这根线照常激活。
- 依赖都有时，`weave` 等织入体第一次执行完，再等能进的 `during` 都执行完或者停在等时间上，才返回。等 `during` 的时候不拨虚拟时钟，所以一直循环的 `during`（例如每 200 毫秒看一次）停在第一次 `wait` 时就返回；后面的部分，要在测试里 `wait` 才会做。织入体自己的 `wait` 照常拨时钟。
- 没有 `give` 的依赖就不提供：`optional` 的依赖可以有意缺席；必需的依赖缺席时，被测的线不激活，调用它的工具会让测试失败（`testing.call_json` 返回 `err(ToolErr.inactive)`）。
- **换名字**：`weave 线名 as 键` 织入时，这根线唯一的 `give` 对别的线来说叫 `键`。现成的假的提供方（4.1）只有一个固定的键，被测的线叫别的名字，或者同一个接口要两个时，就这样写。线没有 `give` 或者有几个时报 X0470。句柄上还是用原来的键：`const p = weave testing.FakeFolder as photos` 以后写 `p.folder.list("")`。
- 别的模块的线不用写 `pub`，在测试文件里可以直接织入（X0171 说的是测试文件以外）。
- 织入失败（织入体 `fail`、断线）时测试失败。
- 测试结束时（不论成败），先撤销测试里直接调用的 `act`（`h.键.成员`，按相反顺序），再按织入的相反顺序拆出这个测试织入的、还在的全部线。
- 第一版的测试按顺序装配：`together` 的分支里不能写 `weave`、`testing.remove`（X0474）。

### 3.2　句柄能做什么

设 `h` 是线 `S` 的句柄：

| 写法 | 含义 |
|---|---|
| `h.工具(参数)` | 用 X 的值调用 `S` 的工具，参数和结果按工具的签名检查。经过工具的入口，入口照常检查参数的限制（agent.md 第 3 节） |
| `h.键.成员(参数)` | 调用 `S` 用 `give 键` 提供的接口的 `fn`、`act` 成员，经提供方的调用队列，和别的线调用它一样 |
| `testing.call_json(h: h, name: "工具", args: "JSON 参数")` | 像模型那样用 JSON 调用工具（第 4 节） |
| `testing.remove(h)` | 提前拆出这根线：先撤销测试里直接调用的、指向它的 `act`，再照常拆出；依赖它的线停止激活。已经拆出的再 `remove` 什么也不做 |

- 工具的调用失败（工具 `cancel`、参数不满足限制、线没有激活或已经拆出），测试失败，失败的原因就是工具报告的原因。要检查"会被拒绝"，用 `testing.call_json`，它把失败当作值返回。
- 被调用的线**断线**（工具体 `fail`、越界等）时，测试总是失败，用 `testing.call_json` 调用也一样：断线是缺陷，不是可以预期的结果。
- 工具、接口成员返回的值在测试结束以前一直有效，提前 `remove` 以后也能用。
- 句柄可以存进局部变量、传给测试文件里的函数；类型写作线的名字。`h.键` 是接口，不能当作值（同 X0453），只能接着调用成员（X0471）。`S` 没有这个工具或 `give` 键时报 X0471。
- 返回 `Preview[T]` 的工具先给草稿，见 3.3。

### 3.3　先看草稿，再提交

在测试里调用返回 `Preview[T]` 的工具（types.md 9.4），只执行 `draft`，得到一份 `testing.Draft[T]`：

```x
const d = n.clear("买")
expect d.value == ["买菜", "买书"]     // 给用户看的内容，这时什么也没有改
expect d.approve() == ok(())           // 像用户同意了那样提交：执行 apply
```

- `d.value` 是草稿的内容，类型是 `T`，在测试结束以前一直能读，提交、拆出以后也一样。
- `d.approve()` 执行 `apply`，用的是出草稿时的参数和这一份草稿。结果是 `Result[Unit, testing.ApproveErr]`：
  - `ok(())`：做成了；
  - `err(failed(message))`：`apply` 里的 `?` 遇到了错误，这次提交做过的效应已经撤销，`message` 是原因；
  - `err(gone)`：草稿作废了，已经提交过一次，或者线已经拆出。
- `draft` 里的 `?` 遇到错误、参数不满足限制时，测试失败，和普通工具一样。`apply` 断线时测试失败。
- 可以同时有几份草稿，按任何顺序提交。没有提交的，测试结束时作废，不算残留。
- 不写 `use std.testing` 也能用；要写出 `testing.Draft`、`testing.ApproveErr` 这些名字时才要写。
- `testing.call_json` 调用这种工具仍然得到 `failed`：它只有一次调用、一个结果，没有地方提交。

## 4　`std.testing`

只能在测试文件里 `use std.testing`（X0473）。

```x
/// 用 JSON 调用工具的结果。
pub choice ToolErr {
    /// 参数不符合工具说明（宿主按 Schema 拒绝），或者不满足入口检查的限制。
    bad_args(message: String)
    /// 工具 `cancel` 了（例如 `?` 遇到了错误），或者工具返回 `Preview`（用 3.3 的写法）。
    /// 线断线不在这里：测试直接失败。
    failed(message: String)
    /// 这根线没有这个工具。
    no_tool
    /// 这根线没有激活（必需的依赖缺席），或者已经拆出。
    inactive
}

/// 像模型那样调用工具：先按工具说明校验 JSON，再经工具的入口执行。成功时返回结果的 JSON。
pub fn call_json(h: Handle, name: String, args: String) -> Result[String, ToolErr]

/// 提前拆出一根线。
pub fn remove(h: Handle)

/// 返回 `Preview[T]` 的工具给出的草稿（3.3）。
pub record Draft[T] {
    value: T
    id: I64
}

/// 提交草稿时的失败。
pub choice ApproveErr {
    failed(message: String)
    gone
}

/// 像用户同意了那样提交这份草稿。
pub fn (d: Draft[T]) approve() -> Result[Unit, ApproveErr]
```

`Handle` 是任何线的句柄：句柄传给 `Handle` 类型的参数时自动转换，反过来不行。以后的辅助函数（换线、假模型、许可）都放在这个模块里。

### 4.1　现成的假的提供方

都是普通的线，有自己的工具，用来布置场景、查看收到了什么。东西都在内存里，每个测试各自一份。

| 线 | 提供 | 工具 |
|---|---|---|
| `FakeFolder` | `folder: fs.Folder@1` | `put(path:, body:)`、`put_bytes(path:, data:)` 事先放文件；`content(path)` 是现在的内容，`paths()` 是所有文件；`read_only()` 从现在起只放行读；`fail_next(why)` 下一次读写失败 |
| `FakeSystemFolder` | `folder: system.Folder@1` | `fail_next(why)` 为下一次返回 `Result` 的文件操作指定完整的 `system.SystemErr` |
| `FakeProgram` | `program: process.Program@1` | `answer(out)`、`answer_failure(code:, message:)`、`fail_next(why)` 依次准备每次运行的结果；`calls()` 是每次收到的 `process.Call` |
| `FakeTerminal` | `term: cli.Terminal@1` | `type_in(s)` 准备输入，可以多次准备，用完以后再读就是结束；`be_terminal()` 从现在起标准输出是终端，平时不是；`output()`、`output_bytes()` 是写到标准输出的全部内容，`errors()` 是写到标准错误的 |
| `FakeEvents` | `events: system.Events@1` | 用 `advance(delta)` 推进时间，`fail(id, cause)` 注入故障，见第 4.2 节 |
| `FakeSystemProgram` | `program: system.Program@1` | `answer(output)` 和 `fail_next(why)` 依次准备 `system.ProcessOutput` 和 `system.ProcessFailure`。`calls()` 是按顺序收到的 `process.Call` |
| `FakeHttp` | `http: net.Http@1` | `answer(part:, res:)`、`refuse(part:, why:)` 给网址里有 `part` 的请求准备回答，后准备的优先；`slow_down(by)` 每个回答都等这么久；`requests()` 是收到过的请求 |
| `FakeLive` | `live: net.Live@1` | `answer(part:, chunks:)` 准备一块一块的正文，状态码 200；`answer_bytes(part:, chunks:)` 用字节准备，能测断在一个汉字中间；`answer_with(part:, res:)` 准备别的状态码；`break_off(part:, chunks:, why:)` 给出几块以后断开；`refuse(part:, why:)` 连不上；`slow_down(by)` 每一块都等这么久；`requests()` 是收到过的请求 |

- `FakeFolder` 的路径规则、大小限制、返回哪种错误，都和宿主给的一样（fs.md 第 2、3 节）；修改的时刻用虚拟时钟。不一样的有：名字一律分大小写，不模拟回收站和磁盘满。
- `FakeSystemFolder` 依赖 `storage: fs.Folder@1`。先 `weave testing.FakeFolder as storage`，再 `weave testing.FakeSystemFolder as files`。用前者准备和查看文件。多个后者使用同一个 `storage` 时共享内容，各有自己的待交付错误。平时每次只转交一次操作，成功值原样返回，错误用 `system.from_fs` 转换，操作名为 `fs.` 加成员名，来源 `unknown`，原始码 `not_recorded`。
- `FakeSystemFolder.fail_next` 保留传入的全部字段。再次指定会覆盖上一次。`place` 和 `can_write` 不消耗错误，`read` 的负起点或负长度仍先断线。交付指定错误时不访问 `storage`，不消耗它的待交付错误。模拟部分写入时，须自己布置已写入的内容。
- `FakeProgram` 没有准备结果时返回 `failed`，写明是第几次运行。
- `FakeSystemProgram` 不启动程序。`place()` 返回占位名 `fake-program`，不消耗结果。每次 `run` 记录一次请求，顺序取出一项，保留全部字段。队列为空时给 `library` 的 `other("unplanned")`，阶段为 `request`，状态为 `not_started`。时限和停止须通过预先给定的结果模拟。
- `FakeLive` 不模拟“打开它的那次调用结束时自动关”（net.md 第 5 节）。`net.Socket` 没有现成的假线，自己写一根 `give` 它的。
- `FakeHttp` 没有准备的网址是 `refused`；等的时间超过请求的 `timeout` 时，到时限返回 `timeout`；`read` 照样只收 GET、HEAD。它不检查 `x.pack` 的网络权限。

### 4.2　虚拟事件提供方

`const p = weave testing.FakeEvents` 提供 [system.Events@1](std.md#185events1)，通过 `p.events` 操作。每个实例从 0 毫秒开始，真实等待不推动虚拟时间。`p.advance(delta)` 接受非负 I64 毫秒，结算到期等待后返回新时间。负数或相加溢出返回 invalid_position，时间和任务保持原状。`p.fail(id, cause)` 仅在任务仍待决时保存故障并返回 true。已结束但未领取时返回 false，未知或已领取编号报 invalid_state。按不同顺序调用 advance、send、stop 和 fail 可以复现竞争，无需睡眠或系统设备。

## 5　测试的外界

每个测试有自己的运行时和一份外界，测试之间互不影响，可以并行。

- **离线**：测试里不能碰真的文件、网络、模型和环境。碰到时这个测试失败并说明碰了什么，不会悄悄用真的。需要外界时用假的提供方（第 3 节、4.1）。
- **虚拟时钟**：`time.now()`、`time.monotonic()`、`wait`、`within` 的时间预算都用测试宿主的虚拟时钟（xir.md 7.3）。时钟从 2000-01-01 00:00:00 UTC 开始；只在这个测试的全部激活都在等定时器时才前进，直接跳到最早的唤醒时间。所以测试里 `wait 1h` 立刻完成，结果确定。要让时间过去，就在测试里 `wait`。
- **残留检查**：测试结束、全部拆出以后，宿主检查没有遗留的映射、主人和草稿，有就算失败。

### 5.1　自动检查 `act` 的撤销

不用写代码。测试通过以后，`x test` 接着看这个测试里做过 `act` 的线（提供 `act` 的那一根），有两项检查，不对就算这个测试失败：

1. **撤销检查。** 做过的 `act` 全部撤销以后，`backward` 改的字段要回到织入体执行完时的值。撤少了、撤多了、加减写反了，都查得出来。
2. **交换检查。** 接口里写了 `commutes` 的 `act`，做了两次以上时，把这个测试再运行一遍，换一种次序撤销：先做的先撤，先织入的使用者先拆。两遍留下的字段要一样。常见的错是把旧值整个写回去：

```x
act put(v: I64) -> I64 commutes {     // 不该写 commutes
    forward {
        const old = data
        set data = v
        return old
    }
    backward(old) {
        set data = old                // 后来的人改的也一起盖掉了
    }
}
```

**哪些字段不查**，免得误报：

- 除了 `act`，还有别的地方会改的字段（工具、接口的 `fn`、`during`）：说不清是谁改的。织入体开始时改的不算。
- 线 `do` 自己的 `act`：比较的时候它们还没有撤销。要查这个 `act`，就从测试里或者别的线调用它。
- `backward` 没有提到的字段，撤销检查不管。`forward` 里只增不减的编号、累计次数本来就不用撤回去。所以**忘了撤销某个字段查不出来**，要自己写测试。
- 记录写到字段这一层：`set state.value = ...` 只查 `state.value`。撤销时把整个记录换掉的（`set state = State { ... }`）不查。
- 不能写成 JSON 的值（agent.md 第 2 节）。

小数差不到 10⁻⁹（大于 1 的按比例算）、`Map` 的先后不同，都算一样。交换检查不看两次 `forward` 谁先谁后，只看撤销的次序。撤销时把编号放回一张空闲表、留着以后再用的，两种次序留下的表会不一样：放进 `Map`，或者放进去以后排好序。

这两项只看线的字段。膜的字段由宿主负责恢复；残留的映射、主人由上面的残留检查负责。

## 6　`x test`

```
x test [路径...] [-k 文字] [--json] [--update] [--timeout 秒]
```

- **路径**：文件或目录，默认当前目录。目录按模块找出全部 `_test.x`；给的是普通文件时，测试它所在的模块。
- `-k 文字`：只运行说明里含有这段文字的测试。
- `--timeout 秒`：每个测试的真实时间上限，默认 10。测试在子进程里运行，超时就结束子进程，这个测试算失败（超时）。虚拟时钟不受它影响。
- `--json`：每个测试输出一行 JSON（第 6.2 节），最后一行是总数。
- `--update`：更新工具说明的快照（第 6.1 节）。

先检查（`x check`），有错误就不运行。退出码：

| 退出码 | 什么时候 |
|---|---|
| 0 | 选中的测试全部运行并且通过，快照也相同；没有选中任何测试时也是 0 |
| 1 | 有测试失败、有测试没能运行（`skip`），或者快照不同 |
| 2 | 参数、检查或降级有错误，没有运行测试 |

没能运行不能算通过，例如少了测试宿主 `xtest`。`-k` 一个测试也没选中时，在标准错误里说明。自动验收还要看最后一行的 `total` 大于 0，并且等于 `pass`。

### 6.1　工具说明的快照

工具说明（agent.md 第 1 节）是给模型的接口，改了它模型就可能用错。`x test` 对被测模块里每根有工具的线（不含测试文件里的线），把生成的工具说明和 `模块目录/_snapshots/线名.tools.json` 比较：

- 文件存在、内容不同：失败，显示两边不同的行；
- 文件不存在：跳过；
- `--update`：把现在的工具说明写进去（新建或覆盖），并列出写了哪些文件。

快照文件应当提交进库。它只看说明，不代替行为测试。

### 6.2　输出

人看的输出：

```
PASS counter/counter_test.x:22 加一以后能读到
FAIL counter/counter_test.x:29 加到上限
  expect c.count.value() == 100  (counter/counter_test.x:32:5)
    c.count.value() = 99
  run again: x test counter/counter_test.x -k "加到上限"
SNAP counter/_snapshots/Counter.tools.json differs from the current tool descriptions
  - "description": "增加计数",
  + "description": "增加计数。by 是增加多少",
  to accept the new descriptions: x test --update
2 tests: 1 passed, 1 failed; 1 snapshot out of date
```

`--json` 每个测试一行：

```json
{"test": "加到上限", "file": "counter/counter_test.x", "line": 29, "status": "fail",
 "reason": "expect", "expect": {"line": 32, "col": 5, "source": "c.count.value() == 100",
 "values": [{"source": "c.count.value()", "value": 99}]},
 "text": "expect c.count.value() == 100  (counter/counter_test.x:32:5)\n  c.count.value() = 99",
 "logs": ["…"], "rerun": "x test counter/counter_test.x -k \"加到上限\"", "platform": "windows-x64"}
```

- `status`：`pass`、`fail`；找不到测试宿主 `xtest`、或者代码生成还不支持测试单元时是 `skip`，`message` 说明原因；
- `reason`（失败时）：`expect`、`tool`（工具调用失败）、`weave`（织入失败）、`fail`（测试体 `fail` 或断线）、`offline`（碰了真的外界）、`leak`（残留）、`timeout`、`undo`（撤销检查）、`commutes`（交换检查，5.1）；`host`：测试宿主自己出了错（异常退出、最后一行不是约定的 JSON），`message` 里是退出码和它标准错误的最后几行；
- 工具、织入失败，`undo`、`commutes` 时有 `message`；`logs` 是测试里 `log` 的输出，最多 50 行；
- `text`（没通过或没运行时）：哪里不对，和给人看的输出一样，可以有几行；快照不同的那一行也有；
- 检查、降级有错误时没有运行测试，每条诊断一行，格式同 `x check --json`（diagnostics.md 第 1 节）；
- 输出里不出现环境变量、凭据和文件的正文。

最后一行：`{"summary": {"total": 2, "pass": 1, "fail": 1, "skip": 0, "snapshots": 1}}`。

## 7　编译：测试单元

见 xir.md 第 14 节。要点：

- 每个被测模块编译成一个**测试单元** `unit "模块全名.tests" test`，每个 `test` 块是其中的一个 `step call` 函数，头部列出测试、`expect` 和 `weave` 用到的线（`target`）；
- 被测模块和测试文件里的线照常编译成线的镜像（`线的全名.xs`），`weave` 按线的全名找镜像；测试单元的镜像是 `模块全名.tests.xs`，只有测试宿主能运行；
- 测试里的 `weave`、工具调用、接口调用、`call_json`、`remove`、`expect` 的失败，降级成只能写在测试单元里的宿主操作。

## 8　测试宿主（Codex）

`x test` 编译出测试单元和各根线的镜像，为每个测试启动一个子进程运行测试宿主：

```
xtest <测试单元的镜像> --images <目录> --test <序号>
```

- `--images` 目录里是 `weave` 要的线镜像，有工具的线旁边照 `x build` 的样子放着工具说明 `线的全名.tools.json`（工具的入口检查要用）；`--test` 是测试单元里 `test` 行的序号，从 0 开始；
- 标准输出的最后一行是一个 JSON：`{"status": "pass"}`，或者 `{"status": "fail", "reason": "expect", "expect": 0, "values": [99], "logs": [...]}`（`reason` 同 6.2；工具、织入、断线、离线时带 `message`）。源码、位置由 `x test` 从测试单元的头部补上；
- 退出码：通过 0，测试失败 1，用法错误 2。`x test` 在退出码是 0 或 1 时都读最后一行；
- 真实时间的超时由 `x test` 结束子进程，测试宿主不管；
- 通过时，做过 `act` 的线的字段也写在这个 JSON 里，比较由 `x test` 来做（5.1，格式见 xir.md 14.5）；加上 `--undo first` 时换一种撤销的次序。

测试宿主负责：每个测试独立的运行时、按 `weave` 织入和拆出、离线、虚拟时钟、账本和收尾、残留检查、把 `expect` 的值按类型表编码成 JSON。

## 9　以后再定

- 换线 `testing.replace`（K1 的端到端测试现在用 `xhost --replace`）；
- 假模型、可设种子的随机数；
- 按工具说明自动生成参数、预算检查（summary 的"以后"）；
- 用 X 的值调用工具时，检查"入口会拒绝"的写法。
