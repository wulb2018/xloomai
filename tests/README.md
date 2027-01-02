# 测试规则

编码会话不写测试员的用例，只写**测试范围**。测试员照需求单的验收和规范写用例。协作总规则见 [../AGENTS.md](../AGENTS.md)。

## 1　目录

```
tests/
├── README.md          本文件（语言区域维护）
├── scope/             测试范围，文件名为 <任务号>.md，旧文件保留原名
├── runner/            运行测试的脚本（语言区域维护），例如 Linux 测试脚本 linux.sh（第 7 节）
├── tester_a/          测试员专用，别人不碰
│   ├── cases/         X 源码用例（.x）和 XIR 用例（.xir），用 x cases 运行
│   ├── tests/         Rust 集成测试（可选），用 cargo test 运行
│   └── FINDINGS.md    发现的问题
└── tester_b/          也归测试员，保留原测试员 B 的用例，结构同上
```

**测试员只能在这两个目录里新建、修改文件。** 不改源码，不改测试范围。在 `xloomai.com/`（`test` 分支）里工作。开工和合入步骤见工作目录外的 `../team/roles/test.md`。

## 2　领任务

1. 在工作目录运行 `python ../team/team.py status test`，照列出的需求单写用例。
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
// expect: error X0003 @ 5
fn f() {
    const a = "a\qb"
}
```

**测试文件用例：** 文件名以 `_test.x` 结尾的用例（例如 `002-expect-in-for_test.x`）会按测试文件分析，里面才能写 `test` 块（规范 2.1、5.11）。其他用例按普通文件分析。

| 指令 | 含义 |
|---|---|
| `// case: 说明` | 必写。一句话说明测什么 |
| `// stage: 阶段` | 可省略，默认 `syntax`。见下面的阶段表。尚未实现的阶段会显示 SKIP，等实现后自动生效 |
| `// expect: ok` | 期望没有任何诊断 |
| `// expect: error XNNNN @ 行号` | 期望在该行报这个错误码。`@ 行号` 可省略；可以写多行，表示期望多个错误 |
| `// expect: warning XNNNN @ 行号` | 同上，期望的是**警告**（目前只有 `X0460`，见 spec/diagnostics.md 第 1 节）。警告码写成 `error`、错误码写成 `warning`，都算用例头格式错误 |

判定规则：

- 每条 `expect: error` / `expect: warning` 都必须出现（写了行号的，行号也必须对上）；
- 实际出现的诊断（包括警告），错误码都必须在期望的范围内，不能多出别的错误码；
- `expect: ok` 和 `expect: error` / `expect: warning` 不能同时出现：`ok` 表示连警告也没有；
- `lower` 阶段：只有警告时照常降级。

**行号从文件第 1 行算起，包括开头的注释行。** 写完用例先数清楚行号。

阶段表：

| 阶段 | 检查什么 | 状态 |
|---|---|---|
| `syntax` | 词法、布局、语法分析（grammar.md） | ✅ 已实现 |
| `names` | 在 `syntax` 之上，再做包、模块、`use` 和名字解析（modules.md） | ✅ 已实现 |
| `types` | 在 `names` 之上，再做类型与效应检查（types.md）。旧写法 `sema` 等同于 `types` | ✅ 已实现 |
| `xir` | 只用于 `.xir` 用例：读入并校验 XIR（xir.md），见 3.2 | ✅ 已实现 |
| `lower` | 在 `types` 之上，没有错误时再降级成 XIR（xir.md 第 12 节），见 3.3 | ✅ 已实现 |
| `fmt` | 整理格式（format.md），只用于单文件用例，见 3.4 | ✅ 已实现 |

单文件用例按**单文件模块**分析（modules.md 1.2）：同一个目录里的几个用例互相看不见，只能 `use` 标准库。

### 3.1　包用例：测多文件、`use` 和依赖

一个目录里有 `x.pack`，并且 `x.pack` 开头写了 `// case:`，**整个目录算一个用例**。目录里的文件不再各自算用例。

```
tests/tester_b/cases/m2/d02-use/004-private-item/
├── x.pack              // case、stage、expect: ok 写在这里
├── money/money.x       // 模块 shop.money
└── cart/cart.x         // 模块 shop.cart；它自己的 expect: error 写在它自己开头
```

```
// case: 别的模块用了没写 pub 的函数
// stage: names
pack shop @1.0.0
```

```x
// expect: error X0171 @ 4
use shop.money
fn total() -> I64 {
    return money.helper()
}
```

- `// case:` 和 `// stage:` 只写在根目录的 `x.pack` 开头。
- 每个 `.x` 文件和每个 `x.pack`，各自在开头用 `// expect: error XNNNN @ 行号` 写**它自己**里面期望的错误，行号按它自己的行数算。没写的文件期望没有错误。
- 整个用例一个错误都不期望时，在根目录的 `x.pack` 里写 `// expect: ok`。
- 依赖的包放在用例目录里面（例如 `libs/lib/x.pack`），用 `depend lib from path "libs/lib"` 引入。它的 `x.pack` 不写 `// case:`，就不会被当成另一个用例。

### 3.2　XIR 用例：测中间表示

一个 `.xir` 文件也是一个用例，写的是 XIR 的文本格式（spec/xir.md 第 9 节），按 xir.md 第 10 节校验。用例头的写法和 `.x` 用例相同（XIR 的注释也是 `//`），`// stage:` 可以省略，写的话只能是 `xir`：

```
// case: host.timer 只能用在 step 函数里
// expect: error X1009 @ 14
xir 0.1
unit "m.S"
...
```

- 期望 `ok` 的 XIR 用例还要能**原样打印**：运行器把它读入、打印，再读入、再打印，两次打印的结果必须相同，否则判为失败。
- 写 XIR 用例时可以从 `spec/xir-examples/` 的示例改起。看某个文件的诊断用 `x xir 文件`，看规范的打印结果用 `x xir --print 文件`。

### 3.3　降级用例：测 X → XIR

写 `// stage: lower` 的 `.x` 用例（单文件或包用例都可以）先做和 `types` 一样的检查；**有检查错误时不降级**，按检查的诊断判定。没有检查错误时再降级（xir.md 第 12 节），判定规则：

- 降级做两遍：命令行默认的 xir 0.2（会等待的代码编译成状态机，xir.md 12.6）和旧版 0.1，两遍的结果都按下面的规则判定；
- `// expect: ok`：降级没有报 `X1101`，并且生成的每个单元都通过 XIR 校验、打印后再读入再打印不变；
- `// expect: error X1101 @ 行号`：这一行的写法降级还不支持（xir.md 12.5）。其余部分照常降级，生成的单元同样要通过校验；
- 生成的单元没有通过校验，或者打印往返不一致，一律判为失败（这是降级的缺陷，记进 `FINDINGS.md`）。

```x
// case: 泛型函数按 I64 生成实例
// stage: lower
// expect: ok
fn first[T](xs: List[T]) -> Option[T] {
    return xs.first()
}
fn use_it() -> I64 {
    const x = first(xs: [1, 2]) else {
        return 0
    }
    return x
}
```

这一轮还没有代码生成，**降级的结果还不能运行**：用例只能测"能降级、生成的 XIR 合法、结构符合规范"。生成的代码算得对不对，等端到端（E1）再测。要检查生成的结构（函数的名字和种类、线的头部、用到的宿主操作），用 `x lower 文件` 看打印出来的 XIR，或者写 Rust 测试（第 4 节）。

### 3.4　格式用例：测 `x fmt`

写 `// stage: fmt` 的单文件用例按 [format.md](../spec/format.md) 整理，用例文件就是输入（包括开头的注释）：

- `// expect: ok`，旁边有同名的 `.fmt` 文件（`001-spaces.x` 对应 `001-spaces.x.fmt`）：整理的结果必须和它相同。`.fmt` 文件要包括开头的几行注释；
- `// expect: ok`，没有 `.fmt` 文件：输入已经是规定的格式，整理后不变；
- `// expect: error XNNNN @ 行号`：整理不了，报这些错误；
- 每个 `ok` 用例还会把结果再整理一次，必须不再变化。

比较时不区分 CRLF 和 LF，因为 git 检出时可能换掉它们；要测换行符，用 Rust 测试直接调用 `x_fmt::format`。

**不要对 `tests/` 直接运行 `x fmt`**，它会改写所有用例。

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

要连同名字解析、类型检查一起检查（和 `x check` 一样），用 `x_sema` 库，需要先在自己的 `Cargo.toml` 的 `[dev-dependencies]` 里加上 `x_sema = { path = "../../compiler/sema" }`：

```rust
let report = x_sema::check_paths(&["某个目录或文件"]).unwrap();
for d in &report.diags {
    println!("{}:{}:{} {}", d.file, d.diag.line, d.diag.col, d.diag.code);
}
```

只做到名字解析为止（和 `stage: names` 一样）：`x_sema::check_paths_at(&[...], x_sema::Level::Names)`。

格式用 `x_fmt` 库（`[dev-dependencies]` 里加上 `x_fmt = { path = "../../compiler/fmt" }`）：`x_fmt::format(源码)` 返回整理后的全文，或者 `x_fmt::Error`。

XIR 用 `x_xir` 库（`[dev-dependencies]` 里加上 `x_xir = { path = "../../compiler/xir" }`）：`x_xir::check(文本)` 读入并校验，返回单元和诊断；`x_xir::print(&单元)` 打印；数据结构在 `x_xir::ir`。

降级用 `x_lower` 库（`[dev-dependencies]` 里再加上 `x_lower = { path = "../../compiler/lower" }`）：

```rust
let prog = x_sema::load_program(&["某个目录或文件"]).unwrap();
assert!(prog.report.diags.is_empty());          // 有检查错误时不要降级
let out = x_lower::lower(&prog);
assert!(out.invalid.is_empty());                // 生成的单元都通过了校验
for u in &out.units {
    println!("{}", x_xir::print(u));            // 单元名 u.name，库单元 u.library，线的头部 u.strand
}
for (file, d) in &out.diags {                   // X1101
    println!("{}:{} {}", prog.world.files[*file].path.display(), d.line, d.code);
}
```

`x_lower::lower` 产出 xir 0.1（`x_codegen::build` 由它生成 ABI v5 镜像）。要 0.2（命令行的默认，生成 ABI v6 镜像）用
`x_lower::lower_with(&prog, x_lower::Options { xir: x_xir::Version::V0_2 })`。

命令行：

```powershell
cargo run -p x -- lower 某个文件或目录
```

```powershell
cargo run -p x -- lower 某个文件或目录 --out 输出目录
```

命令行默认产出 xir 0.2，要看旧版加 `--xir 0.1`。

不写 `--out` 时把每个单元打印出来；写了就存成 `输出目录/单元名.xir`，之后可以用 `x xir 输出目录` 再校验一遍。有检查错误时不降级，退出码 1。

```powershell
cargo test -p tester_a
```

### 4.1　长跑测试

同一件事反复做，看宿主占的内存、句柄、线程会不会一直涨：换字段、撤销、取消、限时、织入拆出、换版本、发网络请求、边收边读、WebSocket（都连本机的假服务）、读写文件、运行小程序、装拆插件、挨个问插件，共 22 种。平时不跑，改了运行时、降级或者代码生成以后手动跑一次，约两分钟，最多同时开 4 个宿主：

```powershell
cargo build --workspace
```

```powershell
cargo test -p xhost --test soak -- --ignored --nocapture long_run
```

每种场景打印前后两半的中位数。句柄数增加超过 4 或线程数增加超过 2，算失败。一般场景内存增加超过 1 MiB 也算失败。

“宿主换版本”和“自己换版本”运行时间为普通场景的 4 倍。每相邻两段的内存中位数之差除以两段中点之间的实际换版次数，取这些增长率的中位数。每次换版增长超过 16 字节，或后半段内存中位数比前半段多出超过 4 MiB，都算失败。可用 `SOAK_SECONDS` 指定基础秒数，`SOAK_ONLY` 选择场景（名字的一部分，逗号分隔）。程序在 `runtime/host/tests/soak.rs`。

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

## 7　在 Linux（WSL）上测试

X 要同时支持 Windows 和 Linux。编译器的行为在两个系统上必须完全一致：诊断、行号列号、退出码、`--json` 输出都一样。运行时也一样：`xhost`、`xtest` 在两个系统上运行同一份 `.xs`，事件和结果相同，允许的差别只有 [P1-linux.md](scope/P1-linux.md)"已知差别"列出的几条。所以**每个里程碑除了在 Windows 上跑，还要在 Linux 上跑一遍**。本机的 Linux 环境是 WSL 2 里的 Ubuntu。

### 7.1　第一次使用：安装工具链

在 WSL 里装 Rust（只装在 WSL 的用户目录，不需要 `sudo`）。在 PowerShell 里运行：

```powershell
wsl.exe bash -lc "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y"
```

装好后检查：

```powershell
wsl.exe bash -lc "source ~/.cargo/env && cargo --version && cc --version"
```

`cc` 是链接器。如果提示找不到，先在 WSL 里装上 `sudo apt install build-essential`。

宿主的 TLS 用系统的 OpenSSL，还要装它的开发文件，否则脚本直接提示并退出，退出码为 2：

```powershell
wsl.exe sudo apt install pkg-config libssl-dev
```

本机已经装好了 Rust 1.100、gcc 和 OpenSSL 的开发文件，可以跳过这一节。

### 7.2　运行

在仓库根目录打开 PowerShell，运行：

```powershell
wsl.exe bash tests/runner/linux.sh
```

这个脚本依次检查：规范示例（`x check spec/examples`）、XIR 示例（`x xir spec/xir-examples`）、两位测试员的全部用例（`x cases`）、织入计数器（编译 X 写的计数器，用 `xhost` 真的织入、换线、拆出一次）、整个工作区的 Rust 测试（`cargo test`）。全部通过时最后一行是"Linux 上全部通过。"，退出码为 0；有失败时会列出没通过的用例，退出码为 1。

只想跑一部分时，在脚本后面写上 `x` 的参数：

```powershell
wsl.exe bash tests/runner/linux.sh cases tests/tester_b/cases/g2
```

```powershell
wsl.exe bash tests/runner/linux.sh check tests/tester_a/cases/m1/a03-int/012-bin-invalid-digit.x --json
```

已经在 WSL 的终端里时，进入自己的工作目录（例如 `cd /mnt/e/AI_Projects/claude/Xlang/xloomai.com`）后运行 `bash tests/runner/linux.sh`，效果相同。

### 7.3　脚本做了什么

- 仓库在 Windows 磁盘上（WSL 里路径以 `/mnt/` 开头）时，脚本先把源码复制到 WSL 自己的磁盘 `~/.cache/xloom-<工作目录的名字>`（例如 `xloom-xloomai.com`），只同步源码和测试需要的文件，在副本中编译和测试。两种复制方式都会跳过根目录的 .git、target，以及 ide/target、ide/desktop/target、ide/dist、tools/bench/target、tools/fuzz/target。用例中的同名目录照常复制，下文提到的参考镜像单独带入。
- 这样做有三个原因：WSL 读写 Windows 磁盘很慢；Linux 的编译产物不会混进 Windows 的 `target/`；各个工作目录用各自的副本，几个会话同时跑也互不干扰。
- 每次运行都会按内容比较，把变了的文件复制过去（装了 `rsync` 时；没有时全部重新复制，编译会慢几分钟），所以 Windows 上刚改的用例会立即生效，删掉的用例也不会残留。副本里的时间是复制的时间，不是 Windows 上的，这样 `cargo` 才不会把改过的源码当作没改。**脚本不会往 Windows 的仓库里写任何东西。**
- 脚本编译整个工作区，包括 `runtime/`。
- WSL 副本默认关闭 Cargo 增量编译和 dev、test 的调试符号。仍然保留调试断言和溢出检查。需要源码调试时用 `wsl.exe env CARGO_PROFILE_DEV_DEBUG=2 CARGO_PROFILE_TEST_DEBUG=2 CARGO_INCREMENTAL=1 bash tests/runner/linux.sh`。原生 Linux 工作树和直接运行 Cargo 不受脚本默认值影响。
- 每个副本的 `target/debug` 达 48 GiB 时会提示，脚本不会自动清理。用 `du -sh ~/.cache/xloom-*/target` 查各副本。Ubuntu 内部用 `df -h /` 查空间，还要用 Windows 的 `Get-PSDrive -PSProvider FileSystem` 查虚拟磁盘所在卷。两者的可用空间可能差几百 GiB。宿主卷接近满时先暂停构建，确认没有在途任务并区分自存文件和可重建缓存。删除 Linux 缓存后虚拟磁盘文件仍可能保留原大小。
- Linux 会把读写过的文件留在内存里，跑一次全部有十几 GB，WSL 占着不还给 Windows。所以在 WSL 里用 root 跑时，脚本限制自己这一次最多占 6 GB（文件缓存先让出来），跑完全部归还。要改就设置 `X_LINUX_MEM`，例如 `X_LINUX_MEM=8G`。自己在 WSL 里直接跑 `cargo` 时没有这个限制，跑完记得归还：`wsl.exe -u root sh -c "echo 1 > /proc/sys/vm/drop_caches"`。
- 运行时的测试要用 Rust 写的参考镜像，它们只能在 Windows 上生成（`runtime/rebuild-r1.ps1`）。脚本把 Windows 上已经生成的 `target/r1-regression/target/*/*.xs` 带进副本，所以要先在 Windows 上生成过一次。X 写的镜像在哪个系统上编译都一样，不用带。

### 7.4　写跨平台的测试

用例和 Rust 测试都要在两个系统上通过。写 Rust 测试时注意：

- **找 `x` 可执行文件**：文件名在 Windows 上是 `x.exe`，在 Linux 上是 `x`（用 `cfg!(windows)` 区分）。位置优先读环境变量 `CARGO_TARGET_DIR`，没有设置时才用 `<仓库>/target/debug/`。
- **拼路径**用 `Path::join`，不要手写 `\` 或 `/`；比较输出里的路径时，两种分隔符都要接受。
- **临时文件**放在 `std::env::temp_dir()` 下，不要写死 `C:\` 或 `/tmp`。
- **换行**：不要假设源码文件是 CRLF 还是 LF。要测换行时，在测试代码里直接写 `\r\n` 或 `\n`。
- **非 UTF-8 文件名**在两个系统上表现不同，不要用。
- **不要给整个测试文件写只在 Windows 上编译的条件**（`#![cfg(... target_os = "windows" ...)]`）：在 Linux 上它编译成空文件，不报错，也什么都没测。确实只有 Windows 才有的功能，只限制那一个用例，并在旁边写明原因。

现有的运行时测试里还有这样写的文件，脚本最后会提示有几个没测到。怎么改见 [P1-linux.md](scope/P1-linux.md) 的"先做"一节，由测试员改。

在 Windows 上通过、在 Linux 上失败（或者反过来）的用例，照样记进 `FINDINGS.md`，在"实际"一行写明平台，例如"Linux（WSL）上第 5 行报 X0002，Windows 上正常"。

## 8　合入以前还要跑什么

`cargo test` 不运行下面两组源码用例。每次合入前都要在仓库根目录另跑这两条命令。

```
cargo run -p x -- cases tests/tester_a/cases
cargo run -p x -- cases tests/tester_b/cases
```

## 9　macOS 自动测试

`.github/workflows/test.yml` 调用 `tools/ci/crates.py`。推送到 `master`、`claude`、`codex`、`linux` 时自动运行，通常需要 6 到 12 分钟。只改 `docs/`、`site/` 或 `*.md` 时不运行。打开 [macOS 测试记录](https://github.com/wulb2018/xloomai/actions/workflows/test.yml)，选一次运行，看 Summary 表。

编译器的 crate 编不过、测试或源码用例失败，都会显示失败。运行时的 crate 编不过只列出结果，不阻止合入。macOS 上还没有 `xhost` 或 `xtest`，暂时跳过 `x` 中依赖它们的 6 个测试。
