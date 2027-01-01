//! 别的语言的名字：名字、方法写错时，说出 X 里叫什么、怎么写。
//!
//! 语法和类型名的在 `x_syntax` 的 habits.rs。这里只换提示，诊断码和位置不变。
//! 提示里写到的名字都要真的存在，`names_exist` 测试会查。

use crate::builtin;
use crate::ty::Ty;

/// 怎么写，和能直接替换时换成什么。
pub(crate) struct Habit {
    pub hint: String,
    pub replace: Option<String>,
}

fn say(hint: impl Into<String>) -> Option<Habit> {
    Some(Habit { hint: hint.into(), replace: None })
}

fn swap(to: &str) -> Option<Habit> {
    Some(Habit { hint: format!("X 里写作 `{to}`"), replace: Some(to.to_string()) })
}

fn std(module: &str, call: &str) -> Option<Habit> {
    say(format!("写成 `{module}.{call}`，文件开头写 `use std.{module}`"))
}

const PRINT: &str = "输出一行写 `log(\"文字\")`，插入值写 `log(\"n = \\{n}\")`";
const TO_TEXT: &str = "变成文字写 `\"\\{值}\"`";
const NO_ERROR: &str = "X 没有异常：可以预料的失败返回 `err(原因)`，程序写错了用 `fail(\"原因\")`";

/// 没有定义的名字（值、变量、函数）。
pub(crate) fn name(n: &str) -> Option<Habit> {
    match n {
        "None" | "null" | "nil" | "undefined" | "NULL" | "nullptr" | "Nothing" | "Null" => Some(Habit { hint: "没有值写作 `none`，类型是 `Option[...]`".into(), replace: Some("none".into()) }),
        "Some" | "Just" => swap("some"),
        "Ok" => swap("ok"),
        "Err" => swap("err"),
        "True" | "TRUE" => swap("true"),
        "False" | "FALSE" => swap("false"),
        "this" => Some(Habit { hint: "线的字段直接写名字，也可以写 `self.名字`".into(), replace: Some("self".into()) }),
        "print" | "println" | "puts" | "echo" | "printf" => Some(Habit { hint: PRINT.into(), replace: Some("log".into()) }),
        "console" | "fmt" | "System" | "Console" | "stdout" | "sys" | "logging" | "logger" => say(PRINT),
        "io" | "os" => say("输出一行写 `log(\"文字\")`；读写文件用 `std.fs` 的 `Folder`，运行别的程序用 `std.process` 的 `Program`"),
        "eprintln" | "eprint" | "debug" | "warn" | "info" | "trace" => say(PRINT),
        "input" | "readline" | "read_line" | "scanf" | "gets" | "prompt" => say("程序不从键盘读：要的东西写成工具的参数"),
        "len" | "length" | "size" => say("长度写成 `x.len()`"),
        "str" | "string" | "to_string" | "String" | "sprintf" | "format" | "repr" => say(TO_TEXT),
        "int" | "Int" | "parseInt" | "integer" | "atoi" => say("文字变成整数写 `text.parse_int(s)?`（`use std.text`）；小数取整写 `round(x: 值)?`"),
        "float" | "Float" | "double" | "parseFloat" | "Number" => say("文字变成小数写 `text.parse_float(s)?`（`use std.text`）；整数变小数写 `narrow[F64](x)?`"),
        "bool" | "boolean" => say("条件要自己写出比较，例如 `n != 0`、`not s.is_empty()`"),
        "range" => say("数数写 `for i in 0..n {`（不含 n），含 n 写 `0..=n`"),
        "enumerate" => say("要序号写 `for i in 0..xs.len() {`，用 `xs[i]` 取"),
        "zip" => std("collections", "zip(left: xs, right: ys)"),
        "abs" => std("math", "abs(x)"),
        "sqrt" => std("math", "sqrt(x)"),
        "pow" => std("math", "pow(base: x, power: y)"),
        "exp" | "ln" | "sin" | "cos" | "tan" | "log10" => std("math", &format!("{n}(x)")),
        "min" | "max" => say(format!("两个数写 `math.{n}(a: x, b: y)`（`use std.math`）；列表里找写 `xs.{n}()`")),
        "clamp" => std("math", "clamp(x: x, lo: 小, hi: 大)"),
        "Math" => say("写成 `math.sqrt(x)`，文件开头写 `use std.math`；取整写 `floor(x: 值)?`、`round(x: 值)?`"),
        "sum" => say("写成 `xs.sum()`"),
        "sorted" | "sort" => say("写成 `xs.sorted()`、`xs.sorted_by(|x| x.字段)`，得到新的列表"),
        "reversed" | "reverse" => say("写成 `xs.reversed()`，得到新的列表"),
        "map" | "filter" | "any" | "all" => say(format!("写成 `xs.{n}(|x| ...)`")),
        "reduce" | "fold" => say("写成 `xs.fold(start: 初值, f: |sum, x| sum + x)`"),
        "append" | "push" => say("写成 `xs.push(值)`"),
        "join" => std("text", "join(parts: xs, sep: \",\")"),
        "list" | "Vec" | "Array" | "vec" => say("列表直接写 `[1, 2]`，空的写 `const xs: List[I64] = []`"),
        "dict" | "Dict" | "HashMap" | "BTreeMap" | "Object" | "Dictionary" => say("空的映射写 `var m: Map[String, I64] = Map.new()`"),
        "set" | "Set" | "HashSet" => say("X 没有集合：用 `Map[值的类型, Bool]`，或者用列表加 `xs.contains(x)`"),
        "sleep" | "delay" | "setTimeout" | "usleep" | "Thread" | "asyncio" | "tokio" => say("等一会儿写 `wait 1s`"),
        "now" | "Date" | "datetime" | "Instant" | "DateTime" => say("现在的时间写 `time.now()`（`use std.time`），要年月日写 `date.now(date.Zone.local)`（`use std.date`）"),
        "rand" | "Random" | "randint" | "randrange" => say("随机数用 `std.random`：先 `var r = random.seeded(random.system_seed())`"),
        "uuid" | "Uuid" | "UUID" => say("标准库没有 uuid：用 `std.random` 取随机数，或者自己在 `keep` 里数编号"),
        "JSON" => say("写成 `json.parse(文字)`、`json.encode(值)`，文件开头写 `use std.json`"),
        "requests" | "axios" | "fetch" | "reqwest" | "urllib" => say("上网要先写依赖 `need http: net.Http@1`（`use std.net`），再 `http.get(网址)?`"),
        "WebSocket" | "websocket" | "websockets" => say("WebSocket 要先写依赖 `need chat: net.Socket@1`（`use std.net`），再 `fire chat.connect(net.Request.get(网址))? compensate none`"),
        "EventSource" | "sse" | "SSE" => say("边收边读要先写依赖 `need live: net.Live@1`（`use std.net`），收到的一块块交给 `net.EventReader` 拆成事件"),
        "open" | "File" | "Path" | "path" | "fopen" => say("读写文件要先写依赖 `need folder: fs.Folder@1`（`use std.fs`），再 `folder.read_text(路径)?`"),
        "panic" | "unreachable" | "todo" | "unimplemented" | "abort" => Some(Habit { hint: "程序写错了用 `fail(\"原因\")`；可以预料的失败返回 `err(原因)`".into(), replace: Some("fail".into()) }),
        "error" | "Error" | "Exception" | "throw" | "raise" | "ValueError" => say(NO_ERROR),
        "cancel" | "reject" | "refuse" | "rollback" => say("要拒绝，就让函数返回 `Result`，写 `return err(原因)`；已经用 `do` 做了的事会自动撤回"),
        "exit" | "quit" => say("程序由外面停止；要停下这根线，用 `fail(\"原因\")`"),
        "pass" | "noop" => say("什么都不做就留空，或者写一行注释；匹配的分支写 `_ => {}`"),
        "assert" | "assert_eq" | "assertEquals" | "assertEqual" | "assertTrue" => say("检查写成 `expect 条件`，只能写在测试里；普通代码里条件不成立就 `fail(\"原因\")`"),
        "typeof" | "type" | "isinstance" | "sizeof" => say("类型在写代码时就确定了，运行时不能问；几种情况之一写成 `choice`，用 `match` 分开"),
        "super" | "base" => say("X 没有继承：公用的部分写成函数，或者单独一根线，用 `need` 依赖它"),
        "require" | "import" | "include" => say("引入写在文件开头：`use std.math`"),
        "spawn" | "go" | "gather" | "Promise" | "async_" => say("几件事同时做，写 `together { ... }`，每件一行"),
        "clone" | "deepcopy" => say("复制一份直接写 `var b = a`；存进线的字段写 `copy(值)`"),
        "divmod" => say("分开写：`a / b` 和 `a % b`"),
        "chr" | "ord" => say("字符和编号互换：`text.code(字符)`、`text.from_code(编号)`（`use std.text`）"),
        _ => None,
    }
}

/// 把预置的类型当函数用：`F64(n)`、`String(n)`、`Map()`。
pub(crate) fn cast(ty: &str) -> Option<String> {
    Some(match ty {
        "F32" | "F64" => format!("整数变小数写 `narrow[{ty}](x)?`；文字变小数写 `text.parse_float(s)?`（`use std.text`）"),
        "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" => {
            format!("数字换类型：一定装得下写 `widen(x)`，可能装不下写 `narrow[{ty}](x)?`，小数取整写 `round(x: 值)?`；文字变数字写 `text.parse_int(s)?`（`use std.text`）")
        }
        "String" => TO_TEXT.to_string(),
        "Bool" => "条件要自己写出比较，例如 `n != 0`".to_string(),
        "Map" => "空的映射写 `Map.new()`，声明时写上类型：`var m: Map[String, I64] = Map.new()`".to_string(),
        "List" => "列表直接写 `[1, 2]`，空的写 `const xs: List[I64] = []`".to_string(),
        "Bytes" => "文字变成字节写 `s.bytes()`；由数字列表变来写 `Bytes.of(items: xs)`".to_string(),
        "Option" => "有值写 `some(值)`，没有写 `none`".to_string(),
        "Result" => "成功写 `ok(值)`，失败写 `err(原因)`".to_string(),
        "Duration" => "一段时间写 `5s`、`100ms`；由数字变来写 `time.from_ns(n * 1_000_000_000)`（`use std.time`）".to_string(),
        "Char" => "字符写成 `'a'`；由编号变来写 `text.from_code(编号)`（`use std.text`）".to_string(),
        _ => return None,
    })
}

/// 模块里没有的名字：`module` 是全名，例如 `std.math`。
pub(crate) fn in_module(module: &str, n: &str) -> Option<Habit> {
    match (module, n) {
        ("std.math", "floor" | "ceil" | "round" | "trunc") => say(format!("取整不用引入：`{n}(x: 值)?`；留几位小数写 `math.{}(x: 值, digits: 2)`", if n == "round" { "round_to" } else if n == "floor" { "floor_to" } else if n == "ceil" { "ceil_to" } else { "trunc_to" })),
        ("std.math", "log" | "log2") => say("自然对数写 `math.ln(x)`，以 10 为底写 `math.log10(x)`"),
        ("std.math", "PI") => swap("pi"),
        ("std.math", "E") => swap("e"),
        ("std.math", "sum") => say("写成 `xs.sum()`"),
        ("std.math", "random") => say("随机数用 `std.random`"),
        ("std.math", "fabs") => swap("abs"),
        ("std.text", "split" | "trim" | "contains" | "starts_with" | "ends_with" | "chars" | "len" | "upper" | "lower" | "bytes" | "is_empty") => {
            say(format!("这是字符串自己的方法：`s.{n}(...)`"))
        }
        ("std.text", "concat") => say("两段接起来写 `a + b`，很多段写 `text.join(parts: xs, sep: \"\")`"),
        ("std.text", "format") => say("插入值写 `\"一共 \\{n} 个\"`，留几位小数写 `text.fixed(x: 值, digits: 2)`"),
        ("std.text", "parse") => say("整数写 `text.parse_int(s)?`，小数写 `text.parse_float(s)?`"),
        ("std.text", "index_of" | "indexOf" | "search") => swap("find"),
        ("std.text", "substring" | "substr") => swap("slice"),
        ("std.json", "loads" | "from_string" | "from_str" | "load") => say("变成自己的类型写 `json.decode[类型](文字)?`；不知道形状时写 `json.parse(文字)?`"),
        ("std.json", "dumps" | "stringify" | "to_string" | "write" | "dump" | "serialize") => swap("encode"),
        ("std.json", "deserialize") => swap("decode"),
        ("std.json", "Json" | "JsonValue") => swap("Value"),
        ("std.time", "sleep" | "after") => say("等一会儿写 `wait 1s`"),
        ("std.time", "time" | "timestamp" | "time_ms" | "now_ms") => say("现在的时间写 `time.now()`，变成毫秒数写 `time.unix_ms(time.now())`"),
        ("std.time", "Duration") => say("`Duration` 不用引入，直接写；一段时间写 `5s`、`100ms`"),
        ("std.time", "elapsed") => swap("since"),
        ("std.fs", "open" | "read_file" | "read_to_string" | "readFile" | "readFileSync" | "write_file" | "read_text" | "write" | "exists" | "list" | "read_dir" | "remove" | "mkdir") => {
            say("文件要通过依赖读写：线里写 `need folder: fs.Folder@1`，再 `folder.read_text(路径)?`；有没有这个文件用 `folder.about(路径)`")
        }
        ("std.net", "get" | "fetch" | "post" | "request" | "send" | "Client" | "http") => say("上网要通过依赖：线里写 `need http: net.Http@1`，再 `http.get(网址)?`"),
        ("std.net", "stream" | "Stream" | "EventSource" | "iter_lines" | "iter_content") => say("边收边读要通过依赖：线里写 `need live: net.Live@1`，再 `live.open(请求)?`、`live.next(编号)?`"),
        ("std.net", "WebSocket" | "websocket" | "connect" | "ws") => say("WebSocket 要通过依赖：线里写 `need chat: net.Socket@1`，再 `fire chat.connect(net.Request.get(网址))? compensate none`"),
        ("std.random", "random" | "randint" | "rand" | "int" | "range" | "choice" | "shuffle" | "below" | "between") => {
            say("先有一个随机数的来源：`var r = random.seeded(random.system_seed())`，再用它的方法")
        }
        ("std.date", "today") => say("写成 `date.now(date.Zone.local)`"),
        ("std.date", "Date") => swap("DateTime"),
        ("std.process", "run" | "exec" | "spawn" | "Command") => say("运行别的程序要通过依赖：线里写 `need program: process.Program@1`，再 `fire program.run(...) compensate none`"),
        ("std.collections", "HashMap" | "Map" | "OrderedDict" | "defaultdict" | "Counter") => say("映射不用引入：`var m: Map[String, I64] = Map.new()`"),
        ("std.collections", "Set" | "HashSet") => say("X 没有集合：用 `Map[值的类型, Bool]`，或者用列表加 `xs.contains(x)`"),
        _ => None,
    }
}

/// `goodName` → `good_name`。
fn snake(n: &str) -> String {
    let mut s = String::new();
    for c in n.chars() {
        if c.is_ascii_uppercase() {
            if !s.is_empty() {
                s.push('_');
            }
            s.push(c.to_ascii_lowercase());
        } else {
            s.push(c);
        }
    }
    s
}

/// 类型 `t` 上没有的方法或字段 `n`。`call` 是不是写了括号。
///
/// `replace` 是新的方法名；写成字段的（`xs.length`）由调用的地方补上括号。
pub(crate) fn member(t: &Ty, n: &str, call: bool) -> Option<Habit> {
    let names = builtin::names(t);
    let to = |m: &str| {
        debug_assert!(names.contains(&m), "{t} 没有方法 {m}");
        Some(Habit { hint: format!("X 里写作 `{m}()`"), replace: Some(m.to_string()) })
    };
    let low = snake(n);
    // `startsWith` 只是大小写的写法不同。
    if low != n && names.contains(&low.as_str()) {
        return to(&low);
    }
    let low = low.as_str();
    if matches!(low, "to_string" | "to_str" | "str" | "string" | "format" | "display" | "as_string") && !matches!(t, Ty::Bytes | Ty::Str) {
        return say(TO_TEXT);
    }
    if matches!(low, "clone" | "copy" | "cloned" | "copied" | "dup" | "deepcopy" | "to_owned" | "as_ref" | "as_str" | "borrow" | "iter" | "into_iter" | "iterator" | "stream" | "collect" | "to_list" | "to_vec" | "to_array" | "into" | "await") && !(low == "to_list" && *t == Ty::Bytes) {
        return say("不用写，直接用这个值：赋值就是复制，存进线的字段才写 `copy(值)`");
    }
    match t {
        Ty::List(_) => match low {
            "length" | "size" | "len" | "count" if !call || low != "count" => to("len"),
            "append" | "add" | "push_back" | "enqueue" => to("push"),
            "add_all" | "append_all" | "push_all" | "extend_from_slice" => to("extend"),
            "concat" => say("write `collections.concat(a: xs, b: ys)` (`use std.collections`); to add to `xs` itself write `xs.extend(ys)`"),
            "sublist" | "sub_list" | "subarray" => to("slice"),
            "index_of" | "index" | "find_index" | "indexof" => say("找在第几个写 `xs.position(|x| x == 值)`，得到 `Option[I64]`"),
            "includes" | "include" | "has" | "contains_item" => to("contains"),
            "join" => say("写成 `text.join(parts: xs, sep: \",\")`，文件开头写 `use std.text`"),
            "sort" => say("写成 `set xs = xs.sorted()`：`sorted` 返回新的列表"),
            "sort_by" | "sort_by_key" | "order_by" => say("写成 `set xs = xs.sorted_by(|x| x.字段)`：返回新的列表"),
            "sort_with" | "sort_func" | "sort_unstable_by" | "sorted_by_cmp" => say("write `set xs = xs.sorted_with(|a, b| a < b)`: it returns a new list"),
            "sort_descending" | "sorted_desc" => say("写成 `xs.sorted().reversed()`"),
            "reverse" => say("写成 `set xs = xs.reversed()`：返回新的列表"),
            "for_each" | "each" | "foreach" => say("写成 `for x in xs {`"),
            "reduce" | "inject" | "aggregate" => say("写成 `xs.fold(start: 初值, f: |sum, x| sum + x)`"),
            "with_index" | "each_with_index" | "entries" | "indexed" => to("enumerate"),
            "chunk" | "chunked" | "batched" | "each_slice" => to("chunks"),
            "windowed" | "sliding" | "each_cons" => to("windows"),
            "bsearch" => to("binary_search"),
            "at" | "nth" | "get_or_none" | "element_at" => to("get"),
            "pop_front" | "shift" | "popleft" | "remove_first" | "dequeue" => say("写成 `xs.remove(0)`，得到 `Option`"),
            "unshift" | "push_front" | "prepend" | "appendleft" => say("写成 `xs.insert(index: 0, item: 值)`"),
            "remove_at" | "delete" | "delete_at" | "splice" | "del" | "swap_remove" => say("去掉第 i 个写 `xs.remove(i)`；按条件去掉写 `set xs = xs.filter(|x| 留下的条件)`"),
            "retain" | "remove_if" | "remove_all" | "where" | "select" | "reject" => say("写成 `set xs = xs.filter(|x| 留下的条件)`：返回新的列表"),
            "empty" => to("is_empty"),
            "head" => to("first"),
            "tail" | "rest" => say("去掉第一个写 `xs.skip(1)`"),
            "limit" => to("take"),
            "drop" => to("skip"),
            "avg" | "average" | "mean" => say("没有平均值：用 `xs.sum()` 除以个数，先判断不是空的"),
            "distinct" | "dedup" | "uniq" => to("unique"),
            "zip" => say("写成 `collections.zip(left: xs, right: ys)`，文件开头写 `use std.collections`"),
            "some" | "exists" | "any_match" => to("any"),
            "every" | "all_match" => to("all"),
            "compact_map" | "map_not_null" => to("filter_map"),
            "flatten" | "flat" => say("写成 `xs.flat_map(|x| x)`"),
            "find_first" => to("find"),
            "shuffle" | "sample" | "choice" => say("随机用 `std.random`：`var r = random.seeded(random.system_seed())`，再用它的方法"),
            _ => None,
        },
        Ty::Map(..) => match low {
            "length" | "size" | "count" => to("len"),
            "set" | "put" | "add" | "store" | "upsert" => Some(Habit { hint: "写成 `m.insert(key: 键, value: 值)`，已经有的会换掉".into(), replace: Some("insert".into()) }),
            "get_or_default" | "get_or" | "setdefault" | "get_or_else" | "get_or_insert" => say("写成 `m.get(键).unwrap_or(默认值)`"),
            "has" | "contains_key" | "has_key" | "includes" | "exists" | "key_exists" => to("contains"),
            "delete" | "del" | "pop" | "erase" | "discard" | "unset" => to("remove"),
            "items" | "iteritems" | "entry_set" | "pairs" => to("entries"),
            "each" | "for_each" => say("write `for e in m.entries() {` and use `e.key` and `e.value`"),
            "transform_values" | "map" => to("map_values"),
            "entry" | "update" | "merge" | "compute_if_absent" | "and_modify" => say("先取再放：`m.insert(key: k, value: m.get(k).unwrap_or(0) + 1)`"),
            "key_set" => to("keys"),
            "empty" => to("is_empty"),
            _ => None,
        },
        Ty::Str => match low {
            "length" | "size" | "count" => to("len"),
            "to_upper_case" | "to_upper" | "to_uppercase" | "uppercase" | "upcase" | "upper_case" => to("upper"),
            "to_lower_case" | "to_lower" | "to_lowercase" | "lowercase" | "downcase" | "lower_case" => to("lower"),
            "strip" | "trimmed" | "trim_space" => to("trim"),
            "trim_left" | "ltrim" | "lstrip" | "trim_begin" => to("trim_start"),
            "trim_right" | "rtrim" | "rstrip" => to("trim_end"),
            "startswith" | "has_prefix" | "starts" => to("starts_with"),
            "endswith" | "has_suffix" | "ends" => to("ends_with"),
            "includes" | "include" | "has" => to("contains"),
            "substring" | "substr" | "slice" | "sub" | "subsequence" => say("写成 `text.slice(s: s, start: a, end: b)`，文件开头写 `use std.text`"),
            "index_of" | "find" | "index" | "search" | "position" => say("写成 `text.find(s: s, part: \"要找的\")`，得到 `Option[I64]`，文件开头写 `use std.text`"),
            "replace" | "replace_all" | "gsub" | "replacen" => say("写成 `text.replace(s: s, old: \"旧\", new: \"新\")`，文件开头写 `use std.text`"),
            "parse" | "to_int" | "to_i" | "parse_int" | "to_integer" | "as_int" | "to_number" => say("写成 `text.parse_int(s)?`，小数用 `text.parse_float(s)?`，文件开头写 `use std.text`"),
            "to_float" | "to_double" | "parse_float" | "to_f" => say("写成 `text.parse_float(s)?`，文件开头写 `use std.text`"),
            "lines" | "splitlines" | "split_lines" => say("写成 `text.lines(s)`，文件开头写 `use std.text`"),
            "repeat" | "times" => say("写成 `text.repeat(s: s, times: n)`，文件开头写 `use std.text`"),
            "pad_start" | "pad_left" | "rjust" | "zfill" => say("写成 `text.pad_left(s: s, width: 8, fill: ' ')`，文件开头写 `use std.text`"),
            "pad_end" | "pad_right" | "ljust" => say("写成 `text.pad_right(s: s, width: 8, fill: ' ')`，文件开头写 `use std.text`"),
            "char_at" | "at" | "get" | "nth" => say("第 i 个字写 `s.chars()[i]`，可能超出时写 `s.chars().get(i)`"),
            "split_whitespace" | "words" | "fields" => say("写成 `s.split(\" \").filter(|w| not w.is_empty())`"),
            "encode" | "to_bytes" | "as_bytes" | "get_bytes" => to("bytes"),
            "format" => say("插入值写 `\"一共 \\{n} 个\"`"),
            "reverse" | "reversed" => say("写成 `text.from_chars(s.chars().reversed())`，文件开头写 `use std.text`"),
            "concat" | "append" | "push" | "push_str" => say("接起来写 `set s = s + \"后面的\"`；很多段先放进列表，再用 `text.join`"),
            "empty" | "is_blank" => to("is_empty"),
            "to_string" | "to_str" | "str" | "string" => say("它已经是文字，直接用"),
            "join" => say("写成 `text.join(parts: xs, sep: \",\")`，文件开头写 `use std.text`"),
            "first" | "last" => say(format!("写成 `s.chars().{low}()`，得到 `Option[Char]`")),
            _ => None,
        },
        Ty::Bytes => match low {
            "length" | "size" | "count" => to("len"),
            "decode" | "to_string" | "to_str" | "as_str" | "string" => say("写成 `text.decode(b)`，不是 UTF-8 时得到 `none`，文件开头写 `use std.text`"),
            "to_list" | "to_vec" | "to_array" => to("list"),
            "hex" | "to_hex" => say("写成 `encode.hex(b)`，文件开头写 `use std.encode`"),
            _ => None,
        },
        Ty::Int(_) | Ty::Float(_) => match low {
            "abs" if matches!(t, Ty::Int(_)) => say("an unsigned integer is never negative, so it has no `abs`"),
            "abs" => say("write `math.abs(x)` (`use std.math`)"),
            "powi" | "powf" if matches!(t, Ty::Int(_)) => say("write `n.pow(3)`"),
            "pow" | "powi" | "powf" => say("write `math.pow(base: x, power: y)` (`use std.math`)"),
            "popcount" | "bit_count" if matches!(t, Ty::Int(_)) => to("count_ones"),
            "clz" | "nlz" if matches!(t, Ty::Int(_)) => to("leading_zeros"),
            "ctz" | "ntz" if matches!(t, Ty::Int(_)) => to("trailing_zeros"),
            "add_wrapping" | "overflowing_add" if matches!(t, Ty::Int(_)) => to("wrapping_add"),
            "sqrt" | "sin" | "cos" | "tan" | "ln" | "exp" | "log10" => say(format!("写成 `math.{low}(x)`，文件开头写 `use std.math`")),
            "round" | "floor" | "ceil" | "trunc" => say(format!("写成 `{low}(x: 值)?`，得到整数")),
            "to_fixed" | "fixed" => say("写成 `text.fixed(x: 值, digits: 2)`，文件开头写 `use std.text`"),
            "to_int" | "as_int" | "int_value" | "to_i64" => say("小数取整写 `round(x: 值)?`；整数换一种写 `narrow[类型](x)?` 或 `widen(x)`"),
            "to_float" | "as_float" | "to_f64" | "to_double" => say("整数变小数写 `narrow[F64](x)?`"),
            "min" | "max" => say(format!("写成 `math.{low}(a: x, b: y)`，文件开头写 `use std.math`")),
            "clamp" => say("写成 `math.clamp(x: x, lo: 小, hi: 大)`，文件开头写 `use std.math`"),
            _ => None,
        },
        Ty::Opt(_) | Ty::Res(..) => {
            let opt = matches!(t, Ty::Opt(_));
            match low {
                "unwrap" | "expect" | "get" | "value" | "force" | "must" => say("取出里面的值：交给调用方处理写 `值?`；自己处理写 `const v = 值 else { return ... }`；有默认值写 `值.unwrap_or(默认值)`"),
                "is_present" | "has_value" | "is_defined" | "exists" if opt => to("is_some"),
                "is_empty" | "is_null" | "is_nil" if opt => to("is_none"),
                "is_success" | "success" if !opt => to("is_ok"),
                "is_error" | "is_failure" | "failed" if !opt => to("is_err"),
                "or" | "or_default" | "get_or_else" | "value_or" | "or_else" | "unwrap_or_else" | "unwrap_or_default" | "get_or" | "get_or_default" => to("unwrap_or"),
                "flat_map" | "then" | "bind" => to("and_then"),
                "ok_or_else" if opt => to("ok_or"),
                "unwrap_err" | "err_value" if !opt => to("err"),
                "to_option" if !opt => to("ok"),
                "map_error" if !opt => to("map_err"),
                "filter" | "zip" | "map_or" | "catch" => {
                    say(if opt { "用 `match` 分开写：`some(v) => ...`、`none => ...`" } else { "用 `match` 分开写：`ok(v) => ...`、`err(e) => ...`" })
                }
                _ => None,
            }
        }
        Ty::Duration => match low {
            "as_secs" | "seconds" | "as_millis" | "ms" | "millis" | "total_seconds" | "as_nanos" | "secs" => say("变成数字写 `time.to_ns(d)`，得到纳秒数，文件开头写 `use std.time`"),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ty::{FloatK, IntK};

    #[test]
    fn camel_and_wrong_names() {
        let list = Ty::list(Ty::Int(IntK::I64));
        assert_eq!(member(&list, "isEmpty", true).unwrap().replace.as_deref(), Some("is_empty"));
        assert_eq!(member(&list, "length", false).unwrap().replace.as_deref(), Some("len"));
        assert_eq!(member(&Ty::Str, "toUpperCase", true).unwrap().replace.as_deref(), Some("upper"));
        assert_eq!(member(&Ty::Str, "startsWith", true).unwrap().replace.as_deref(), Some("starts_with"));
        assert!(member(&Ty::Int(IntK::I64), "to_string", true).unwrap().hint.contains("\\{"));
        assert!(member(&list, "nonsense", true).is_none());
        assert_eq!(name("None").unwrap().replace.as_deref(), Some("none"));
        assert!(name("my_value").is_none());
    }

    /// `replace` 给出的方法名都是那个类型真有的（`to` 里的断言），每个常见的写法都走一遍。
    #[test]
    fn replacements_exist() {
        let i = Ty::Int(IntK::I64);
        let types = [
            Ty::list(i.clone()),
            Ty::Map(Box::new(Ty::Str), Box::new(i.clone())),
            Ty::Str,
            Ty::Bytes,
            Ty::Float(FloatK::F64),
            Ty::opt(i.clone()),
            Ty::Res(Box::new(i.clone()), Box::new(Ty::Str)),
            Ty::Duration,
            i,
        ];
        // 源码里引号括起来的词都试一遍，新加的写法自动查到。
        for w in include_str!("habits.rs").split('"').filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            for t in &types {
                for call in [true, false] {
                    if let Some(Habit { replace: Some(r), .. }) = member(t, w, call) {
                        assert!(builtin::names(t).contains(&r.as_str()), "{t}.{w} → {r}");
                    }
                }
            }
        }
    }
}
