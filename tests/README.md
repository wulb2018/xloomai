# 测试规则

开发者（Claude、Codex）不写测试用例，只写**测试范围**；测试员 A、B 按测试范围写用例。协作总规则见 [../AGENTS.md](../AGENTS.md)。

## 1　目录

```
tests/
├── README.md          本文件（Claude 维护）
├── scope/             测试范围：<里程碑>-<claude|codex>.md，由开发者写
├── tester_a/          测试员 A 专用，别人不碰
│   ├── cases/         X 源码用例（.x），用 x cases 运行
│   ├── tests/         Rust 集成测试（可选），用 cargo test 运行
│   └── FINDINGS.md    发现的问题
└── tester_b/          测试员 B 专用，结构同上
```

**测试员只能在自己的目录里新建、修改文件。** 不改源码，不改测试范围，不改另一位测试员的用例。

## 2　领任务

1. 打开 `scope/` 下当前里程碑的范围文件，只做标了自己字母（**[A]** 或 **[B]**）的条目。
2. 以 `spec/grammar.md` 和 `spec/diagnostics.md` 为准。实现和规范不一致时，规范是对的，实现的行为记为发现。
3. 规范本身有歧义或矛盾时，同样记进 `FINDINGS.md`，标明"规范疑问"。

## 3　用例文件

一个 `.x` 文件就是一个用例，**只测一个点**。放在 `cases/<里程碑>/<范围条目>/` 下，文件名用 ASCII：

```
tests/tester_a/cases/m1/a06-string/003-bad-escape.x
```

文件开头用注释写明期望：

```x
// case: 字符串里出现不认识的转义 \q
// stage: syntax
// expect: error X0003 @ 4
fn f() {
    const a = "a\qb"
}
```

| 指令 | 含义 |
|---|---|
| `// case: 说明` | 必写。一句话说明测什么 |
| `// stage: 阶段` | 可省略，默认 `syntax`。尚未实现的阶段（如 `sema`）会显示 SKIP，等实现后自动生效 |
| `// expect: ok` | 期望没有任何诊断 |
| `// expect: error XNNNN @ 行号` | 期望在该行报这个错误码。`@ 行号` 可省略；可以写多行，表示期望多个错误 |

判定规则：

- 每条 `expect: error` 都必须出现（写了行号的，行号也必须对上）；
- 实际出现的诊断，错误码都必须在期望的范围内，不能多出别的错误码；
- `expect: ok` 和 `expect: error` 不能同时出现。

**行号从文件第 1 行算起，包括开头的注释行。** 写完用例先数清楚行号。

## 4　运行

```powershell
cargo run -p x -- cases tests/tester_a/cases
```

```powershell
cargo run -p x -- check 某个文件.x --json
```

输出每个用例的 PASS / FAIL / SKIP 和汇总。看具体诊断可以用 `x check`；`--json` 会给出位置、错误码、说明、提示和可机械套用的改法。

需要用 Rust 写的测试（例如检查 JSON 输出的字段、检查语法树的结构），放在自己目录的 `tests/*.rs` 里，通过 `x_syntax` 库调用：

```rust
let parsed = x_syntax::parse_source("fn f() {\n}\n");
assert!(parsed.diags.is_empty());
```

```powershell
cargo test -p tester_a
```

## 5　记录发现

用例失败，并且你确认用例本身写对了，就在自己的 `FINDINGS.md` 末尾追加一节：

```markdown
## F-A-007　未关闭的插值报了两个错误

- 用例：cases/m1/a06-string/011-interp-quote.x
- 范围条目：A6
- 期望：只报 X0006
- 实际：X0006 和 X0002
- 复现：cargo run -p x -- check tests/tester_a/cases/m1/a06-string/011-interp-quote.x
- 状态：待修
```

编号格式 `F-<A|B>-<三位序号>`。开发者修好后会在提交说明里写明修了哪一条；你重新运行确认通过后，把状态改成"已修复"。

开发者认为某个用例写错了，会在范围文件末尾的"答疑"一节里说明理由。由你决定是否修改用例。

## 6　写用例的要求

- 每个范围条目，至少要有正确写法（`expect: ok`）和错误写法两类用例。
- 边界值要测：空的块、空的参数表、只有一个元素、末尾逗号、文件末尾没有换行等。
- 错误用例要写行号，并且尽量让一个用例只触发一个错误码。
- 不要复制粘贴大段相同的代码凑数，每个用例都要测一个新的点。
