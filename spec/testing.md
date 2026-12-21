# X 语言规范 · 单元测试

版本：v0.1 草案（2026-12-21，排期 T4）。第 7 节的 XIR 和第 8 节的测试宿主待 Codex 评审（[需求单 022](../../coord/022-claude-to-codex-t4-test-host.md)）。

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
- 测试文件里可以写记录、函数、线等普通声明，只给测试用。**假的提供方就是测试文件里的普通线**（第 3 节）。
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

- 条件是比较（`==`、`!=`、`<`、`<=`、`>`、`>=`）：显示两边；
- 条件是 `a and b`：等于先 `expect a` 再 `expect b`，哪一半不成立就按哪一半显示；
- 条件是 `a or b`、`not a`：显示 `a`、`b` 里直接写的比较的两边；
- 字面量、常量不显示；同一段源码只显示一次；
- 条件是别的 `Bool` 表达式（例如 `xs.contains(3)`）：只显示源码。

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
- 按写的顺序织入。被测的线 `need` 的接口，由同一个测试里织入的、`give` 了这个接口的线提供，和正式运行时一样按接口和版本配对。所以**先织入假的提供方**，再织入被测的线；反过来写，就是"提供方晚到"的情况，被测的线先不激活，等提供方来了再激活。
- 没有 `give` 的依赖就不提供：`optional` 的依赖可以有意缺席；必需的依赖缺席时，被测的线不激活，调用它的工具会让测试失败。
- 织入失败（织入体 `fail`、断线）时测试失败。
- 测试结束时（不论成败），按织入的相反顺序拆出这个测试织入的全部线。

### 3.2　句柄能做什么

设 `h` 是线 `S` 的句柄：

| 写法 | 含义 |
|---|---|
| `h.工具(参数)` | 用 X 的值调用 `S` 的工具，参数和结果按工具的签名检查。经过工具的入口，入口照常检查参数的限制（agent.md 第 3 节） |
| `h.键.成员(参数)` | 调用 `S` 用 `give 键` 提供的接口的 `fn`、`act` 成员，经提供方的调用队列，和别的线调用它一样 |
| `testing.call_json(h: h, name: "工具", args: "JSON 参数")` | 像模型那样用 JSON 调用工具（第 4 节） |
| `testing.remove(h)` | 提前拆出这根线：照常撤销它的效应，依赖它的线停止激活 |

- 工具的调用失败（工具 `cancel`、参数不满足限制、线没有激活），测试失败，失败的原因就是工具报告的原因。要检查"会被拒绝"，用 `testing.call_json`，它把失败当作值返回。
- 句柄可以存进局部变量、传给测试文件里的函数；类型写作线的名字。`h.键` 是接口，不能当作值（同 X0453），只能接着调用成员（X0471）。`S` 没有这个工具或 `give` 键时报 X0471。
- **返回 `Preview[T]` 的工具**（草稿）第一版不能在测试里调用（X0472），随 T5 的 `std.fs` 和许可的辅助函数一起做。

## 4　`std.testing`

只能在测试文件里 `use std.testing`（X0473）。

```x
/// 用 JSON 调用工具的结果。
pub choice ToolErr {
    /// 参数不符合工具说明（宿主按 Schema 拒绝），或者不满足入口检查的限制。
    bad_args(message: String)
    /// 工具执行失败（`?`、`fail`、`cancel`）。
    failed(message: String)
    /// 这根线没有这个工具。
    no_tool
    /// 这根线没有激活（必需的依赖缺席）。
    inactive
}

/// 像模型那样调用工具：先按工具说明校验 JSON，再经工具的入口执行。成功时返回结果的 JSON。
pub fn call_json(h: Handle, name: String, args: String) -> Result[String, ToolErr]

/// 提前拆出一根线。
pub fn remove(h: Handle)
```

`Handle` 是任何线的句柄：句柄传给 `Handle` 类型的参数时自动转换，反过来不行。以后的辅助函数（换线、假文件系统、假模型、许可）都放在这个模块里。

## 5　测试的外界

每个测试有自己的运行时和一份外界，测试之间互不影响，可以并行。

- **离线**：测试里不能碰真的文件、网络、模型和环境。碰到时这个测试失败并说明碰了什么，不会悄悄用真的。需要外界时用假的提供方（第 3 节），以后用 `std.testing` 的假文件系统、假模型（T5）。
- **虚拟时钟**：`time.now()`、`time.monotonic()`、`wait`、`within` 的时间预算都用测试宿主的虚拟时钟（xir.md 7.3）。时钟从 2000-01-01 00:00:00 UTC 开始；只在这个测试的全部激活都在等定时器时才前进，直接跳到最早的唤醒时间。所以测试里 `wait 1h` 立刻完成，结果确定。要让时间过去，就在测试里 `wait`。
- **残留检查**：测试结束、全部拆出以后，宿主检查没有遗留的映射、主人和草稿，有就算失败。

## 6　`x test`

```
x test [路径...] [-k 文字] [--json] [--update] [--timeout 秒]
```

- **路径**：文件或目录，默认当前目录。目录按模块找出全部 `_test.x`；给的是普通文件时，测试它所在的模块。
- `-k 文字`：只运行说明里含有这段文字的测试。
- `--timeout 秒`：每个测试的真实时间上限，默认 10。测试在子进程里运行，超时就结束子进程，这个测试算失败（超时）。虚拟时钟不受它影响。
- `--json`：每个测试输出一行 JSON（第 6.2 节），最后一行是总数。
- `--update`：更新工具说明的快照（第 6.1 节）。

先检查（`x check`），有错误就不运行。退出码：全部通过 0；有失败的测试 1；参数或检查错误 2。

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
  expect c.count.value() == 100  （counter/counter_test.x:32:5）
    c.count.value() = 99
  重跑：x test counter/counter_test.x -k "加到上限"
SNAP counter/_snapshots/Counter.tools.json 和现在的工具说明不同
  - "description": "增加计数",
  + "description": "增加计数。by 是增加多少",
共 2 个测试：通过 1，失败 1；快照不同 1
```

`--json` 每个测试一行：

```json
{"test": "加到上限", "file": "counter/counter_test.x", "line": 29, "status": "fail",
 "reason": "expect", "expect": {"line": 32, "col": 5, "source": "c.count.value() == 100",
 "values": [{"source": "c.count.value()", "value": 99}]},
 "logs": ["…"], "rerun": "x test counter/counter_test.x -k \"加到上限\"", "platform": "windows-x64"}
```

- `status`：`pass`、`fail`；测试单元和测试宿主做好以前（第 7、8 节），每个测试都是 `skip`，`message` 说明原因；
- `reason`（失败时）：`expect`、`tool`（工具调用失败）、`weave`（织入失败）、`fail`（测试体 `fail` 或断线）、`offline`（碰了真的外界）、`leak`（残留）、`timeout`；
- 工具、织入失败时有 `message`；`logs` 是测试里 `log` 的输出，最多 50 行；
- 输出里不出现环境变量、凭据和文件的正文。

最后一行：`{"summary": {"total": 2, "pass": 1, "fail": 1, "snapshots": 1}}`。

## 7　编译：测试单元

见 xir.md 第 14 节。要点：

- 每个被测模块编译成一个**测试单元** `unit "模块全名.tests" test`，每个 `test` 块是其中的一个函数（会等待的入口，像工具的入口），头部列出测试、`expect` 和 `weave` 用到的线；
- 被测模块和测试文件里的线照常编译成线的镜像，`weave` 按线的全名找镜像；
- 测试里的 `weave`、工具调用、接口调用、`call_json`、`remove`、`expect` 的失败，降级成只能写在测试单元里的宿主操作。

## 8　测试宿主（Codex）

`x test` 编译出测试单元和各根线的镜像，为每个测试启动一个子进程运行测试宿主，读它的 JSON 输出。测试宿主负责：每个测试独立的运行时、按 `weave` 织入和拆出、离线、虚拟时钟、残留检查、把 `expect` 的值按类型表编码成 JSON。约定见需求单 022。

## 9　以后再定

- 草稿工具和许可（T5，和 `std.fs` 一起）；换线 `testing.replace`（K1 的端到端测试现在用 `xhost --replace`）；
- 假文件系统、假模型、可设种子的随机数（T5）；
- 按工具说明自动生成参数、预算检查、自动的撤销与交换检查（summary 的"以后"）；
- 用 X 的值调用工具时，检查"入口会拒绝"的写法。
