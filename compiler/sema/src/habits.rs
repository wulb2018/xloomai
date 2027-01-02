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
    Some(Habit { hint: format!("in X this is written `{to}`"), replace: Some(to.to_string()) })
}

fn std(module: &str, call: &str) -> Option<Habit> {
    say(format!("write `{module}.{call}`, with `use std.{module}` at the top of the file"))
}

const PRINT: &str = "to print a line write `log(\"text\")`, with a value `log(\"n = \\{n}\")`";
const TO_TEXT: &str = "to turn it into text write `\"\\{value}\"`";
const NO_ERROR: &str = "X has no exceptions: for a failure you can expect return `err(reason)`, for a bug in the program use `fail(\"reason\")`";

/// 没有定义的名字（值、变量、函数）。
pub(crate) fn name(n: &str) -> Option<Habit> {
    match n {
        "wrap" => Some(Habit { hint: "did you mean `wrap_to`?".into(), replace: Some("wrap_to".into()) }),
        "None" | "null" | "nil" | "undefined" | "NULL" | "nullptr" | "Nothing" | "Null" => Some(Habit { hint: "write no value as `none`; the type is `Option[...]`".into(), replace: Some("none".into()) }),
        "Some" | "Just" => swap("some"),
        "Ok" => swap("ok"),
        "Err" => swap("err"),
        "True" | "TRUE" => swap("true"),
        "False" | "FALSE" => swap("false"),
        "this" => Some(Habit { hint: "use the name of the field directly, or `self.name`".into(), replace: Some("self".into()) }),
        "print" | "println" | "puts" | "echo" | "printf" => Some(Habit { hint: PRINT.into(), replace: Some("log".into()) }),
        "console" | "fmt" | "System" | "Console" | "stdout" | "sys" | "logging" | "logger" => say(PRINT),
        "io" | "os" => say("to print a line write `log(\"text\")`; for files use `Folder` of `std.fs`, to run programs `Program` of `std.process`"),
        "eprintln" | "eprint" | "debug" | "warn" | "info" | "trace" => say(PRINT),
        "input" | "readline" | "read_line" | "scanf" | "gets" | "prompt" => say("programs do not read from the keyboard: make what you need a parameter of the tool"),
        "len" | "length" | "size" => say("write the length as `x.len()`"),
        "str" | "string" | "to_string" | "String" | "sprintf" | "format" | "repr" => say(TO_TEXT),
        "int" | "Int" | "parseInt" | "integer" | "atoi" => say("to turn text into a whole number write `text.parse_int(s)?` (`use std.text`); to round a fraction `round(x: value)?`"),
        "float" | "Float" | "double" | "parseFloat" | "Number" => say("to turn text into a fraction write `text.parse_float(s)?` (`use std.text`); for a whole number `narrow[F64](x)?`"),
        "bool" | "boolean" => say("a condition must be a comparison, such as `n != 0` or `not s.is_empty()`"),
        "range" => say("write `for i in 0..n {` without n, `0..=n` with n, or `0..n step 2` for every other number"),
        "enumerate" => say("for the index and the item write `for i, x in xs {`"),
        "zip" => std("collections", "zip(left: xs, right: ys)"),
        "abs" => std("math", "abs(x)"),
        "sqrt" => std("math", "sqrt(x)"),
        "pow" => std("math", "pow(base: x, power: y)"),
        "exp" | "ln" | "sin" | "cos" | "tan" | "log10" => std("math", &format!("{n}(x)")),
        "min" | "max" => say(format!("for two numbers write `math.{n}(a: x, b: y)` (`use std.math`); for a list `xs.{n}()`")),
        "clamp" => std("math", "clamp(x: x, lo: low, hi: high)"),
        "Math" => say("write `math.sqrt(x)`, with `use std.math` at the top of the file; to round write `floor(x: value)?` or `round(x: value)?`"),
        "sum" => say("write `xs.sum()`"),
        "sorted" | "sort" => say("write `xs.sorted()` or `xs.sorted_by(|x| x.field)`, which return a new list"),
        "reversed" | "reverse" => say("write `xs.reversed()`, which returns a new list"),
        "map" | "filter" | "any" | "all" => say(format!("write `xs.{n}(|x| ...)`")),
        "reduce" | "fold" => say("write `xs.fold(start: initial, f: |sum, x| sum + x)`"),
        "append" | "push" => say("write `xs.push(value)`"),
        "join" => std("text", "join(parts: xs, sep: \",\")"),
        "list" | "Vec" | "Array" | "vec" => say("write a list as `[1, 2]`, and an empty one as `const xs: List[I64] = []`"),
        "dict" | "Dict" | "HashMap" | "BTreeMap" | "Object" | "Dictionary" => say("write an empty map as `var m: Map[String, I64] = Map.new()`"),
        "set" | "Set" | "HashSet" => say("X has no sets: use `Map[Type, Bool]`, or a list with `xs.contains(x)`"),
        "sleep" | "delay" | "setTimeout" | "usleep" | "Thread" | "asyncio" | "tokio" => say("to wait write `wait 1s`"),
        "now" | "Date" | "datetime" | "Instant" | "DateTime" => say("for the current time write `time.now()` (`use std.time`), for the date `date.now(date.Zone.local)` (`use std.date`)"),
        "rand" | "Random" | "randint" | "randrange" => say("for random numbers use `std.random`: start with `var r = random.seeded(random.system_seed())`"),
        "uuid" | "Uuid" | "UUID" => say("the standard library has no uuid: take random numbers from `std.random`, or count ids in a `keep`"),
        "JSON" => say("write `json.parse(text)` or `json.encode(value)`, with `use std.json` at the top of the file"),
        "requests" | "axios" | "fetch" | "reqwest" | "urllib" => say("to use the network, declare the dependency `need http: net.Http@1` (`use std.net`), then call `http.get(url)?`"),
        "WebSocket" | "websocket" | "websockets" => say("for a WebSocket, declare the dependency `need chat: net.Socket@1` (`use std.net`), then `fire chat.connect(net.Request.get(url))? compensate none`"),
        "EventSource" | "sse" | "SSE" => say("to read while receiving, declare the dependency `need live: net.Live@1` (`use std.net`), and let `net.EventReader` split the chunks into events"),
        "open" | "File" | "Path" | "path" | "fopen" => say("to read and write files, declare the dependency `need folder: fs.Folder@1` (`use std.fs`), then call `folder.read_text(path)?`"),
        "panic" | "unreachable" | "todo" | "unimplemented" | "abort" => Some(Habit { hint: "for a bug in the program use `fail(\"reason\")`; for a failure you can expect return `err(reason)`".into(), replace: Some("fail".into()) }),
        "error" | "Error" | "Exception" | "throw" | "raise" | "ValueError" => say(NO_ERROR),
        "cancel" | "reject" | "refuse" | "rollback" => say("to refuse, let the function return `Result` and write `return err(reason)`; what was already done with `do` is undone"),
        "exit" | "quit" => say("programs are stopped from outside; to stop this strand use `fail(\"reason\")`"),
        "pass" | "noop" => say("to do nothing leave it empty or write a comment; in a match write `_ => {}`"),
        "assert" | "assert_eq" | "assertEquals" | "assertEqual" | "assertTrue" => say("write a check as `expect condition`, only in tests; in ordinary code use `fail(\"reason\")` when the condition is false"),
        "typeof" | "type" | "isinstance" | "sizeof" => say("types are fixed when the code is written and cannot be asked for at run time; for one of several write a `choice` and tell them apart with `match`"),
        "super" | "base" => say("X has no inheritance: put shared code in a function, or in a strand of its own that others `need`"),
        "require" | "import" | "include" => say("imports go at the top of the file: `use std.math`"),
        "spawn" | "go" | "gather" | "Promise" | "async_" => say("to do several things at once write `together { ... }`, one per line"),
        "clone" | "deepcopy" => say("to copy just write `var b = a`; to store into a field of a strand write `copy(value)`"),
        "divmod" => say("write them separately: `a / b` and `a % b`"),
        "chr" | "ord" => say("between a character and its number: `text.code(char)` and `text.from_code(number)` (`use std.text`)"),
        _ => None,
    }
}

/// 把预置的类型当函数用：`F64(n)`、`String(n)`、`Map()`。
pub(crate) fn cast(ty: &str) -> Option<String> {
    Some(match ty {
        "F32" | "F64" => format!("to turn a whole number into a fraction write `narrow[{ty}](x)?`; for text `text.parse_float(s)?` (`use std.text`)"),
        "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" => {
            format!("to change the type of a number: `widen(x)` if it always fits, `narrow[{ty}](x)?` if it may not, `round(x: value)?` to round; for text `text.parse_int(s)?` (`use std.text`)")
        }
        "String" => TO_TEXT.to_string(),
        "Bool" => "a condition must be a comparison, such as `n != 0`".to_string(),
        "Map" => "write an empty map as `Map.new()` and give the type in the declaration: `var m: Map[String, I64] = Map.new()`".to_string(),
        "List" => "write a list as `[1, 2]`, and an empty one as `const xs: List[I64] = []`".to_string(),
        "Bytes" => "to turn text into bytes write `s.bytes()`; for a list of numbers `Bytes.of(items: xs)`".to_string(),
        "Option" => "write a value as `some(value)`, and no value as `none`".to_string(),
        "Result" => "write success as `ok(value)`, and failure as `err(reason)`".to_string(),
        "Duration" => "write a length of time as `5s` or `100ms`; from a number `time.from_ns(n * 1_000_000_000)` (`use std.time`)".to_string(),
        "Char" => "write a character as `'a'`; from its number `text.from_code(number)` (`use std.text`)".to_string(),
        _ => return None,
    })
}

/// 模块里没有的名字：`module` 是全名，例如 `std.math`。
pub(crate) fn in_module(module: &str, n: &str) -> Option<Habit> {
    match (module, n) {
        ("std.math", "floor" | "ceil" | "round" | "trunc") => say(format!("rounding needs no import: `{n}(x: value)?`; to keep some decimals write `math.{}(x: value, digits: 2)`", if n == "round" { "round_to" } else if n == "floor" { "floor_to" } else if n == "ceil" { "ceil_to" } else { "trunc_to" })),
        ("std.math", "log" | "log2") => say("write the natural logarithm as `math.ln(x)`, and base 10 as `math.log10(x)`"),
        ("std.math", "PI") => swap("pi"),
        ("std.math", "E") => swap("e"),
        ("std.math", "sum") => say("write `xs.sum()`"),
        ("std.math", "random") => say("for random numbers use `std.random`"),
        ("std.math", "fabs") => swap("abs"),
        ("std.text", "split" | "trim" | "contains" | "starts_with" | "ends_with" | "chars" | "len" | "upper" | "lower" | "bytes" | "is_empty") => {
            say(format!("this is a method of the string: `s.{n}(...)`"))
        }
        ("std.text", "concat") => say("to join two pieces write `a + b`, for many `text.join(parts: xs, sep: \"\")`"),
        ("std.text", "format") => say("to insert a value write `\"\\{n} in total\"`, to keep some decimals `text.fixed(x: value, digits: 2)`"),
        ("std.text", "parse") => say("for a whole number write `text.parse_int(s)?`, for a fraction `text.parse_float(s)?`"),
        ("std.text", "index_of" | "indexOf" | "search") => swap("find"),
        ("std.text", "substring" | "substr") => swap("slice"),
        ("std.json", "loads" | "from_string" | "from_str" | "load") => say("to get your own type write `json.decode[Type](text)?`; if the shape is unknown `json.parse(text)?`"),
        ("std.json", "dumps" | "stringify" | "to_string" | "write" | "dump" | "serialize") => swap("encode"),
        ("std.json", "deserialize") => swap("decode"),
        ("std.json", "Json" | "JsonValue") => swap("Value"),
        ("std.time", "sleep" | "after") => say("to wait write `wait 1s`"),
        ("std.time", "time" | "timestamp" | "time_ms" | "now_ms") => say("for the current time write `time.now()`, in milliseconds `time.unix_ms(time.now())`"),
        ("std.time", "Duration") => say("`Duration` needs no import; write a length of time as `5s` or `100ms`"),
        ("std.time", "elapsed") => swap("since"),
        ("std.fs", "open" | "read_file" | "read_to_string" | "readFile" | "readFileSync" | "write_file" | "read_text" | "write" | "exists" | "list" | "read_dir" | "remove" | "mkdir") => {
            say("files are read and written through a dependency: write `need folder: fs.Folder@1` in the strand, then `folder.read_text(path)?`; to see whether a file exists use `folder.about(path)`")
        }
        ("std.net", "get" | "fetch" | "post" | "request" | "send" | "Client" | "http") => say("the network is used through a dependency: write `need http: net.Http@1` in the strand, then `http.get(url)?`"),
        ("std.net", "stream" | "Stream" | "EventSource" | "iter_lines" | "iter_content") => say("reading while receiving goes through a dependency: write `need live: net.Live@1` in the strand, then `live.open(request)?` and `live.next(id)?`"),
        ("std.net", "WebSocket" | "websocket" | "connect" | "ws") => say("a WebSocket is used through a dependency: write `need chat: net.Socket@1` in the strand, then `fire chat.connect(net.Request.get(url))? compensate none`"),
        ("std.random", "random" | "randint" | "rand" | "int" | "range" | "choice" | "shuffle" | "below" | "between") => {
            say("start with a source of random numbers: `var r = random.seeded(random.system_seed())`, then use its methods")
        }
        ("std.date", "today") => say("write `date.now(date.Zone.local)`"),
        ("std.date", "Date") => swap("DateTime"),
        ("std.process", "run" | "exec" | "spawn" | "Command") => say("other programs are run through a dependency: write `need program: process.Program@1` in the strand, then `fire program.run(...) compensate none`"),
        ("std.collections", "HashMap" | "Map" | "OrderedDict" | "defaultdict" | "Counter") => say("maps need no import: `var m: Map[String, I64] = Map.new()`"),
        ("std.collections", "Set" | "HashSet") => say("X has no sets: use `Map[Type, Bool]`, or a list with `xs.contains(x)`"),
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
pub(crate) const MAP_VALUE: &str = "`m[k]` gives the value itself; use `m.get(k)` when the key may be missing";

pub(crate) fn member(t: &Ty, n: &str, call: bool) -> Option<Habit> {
    let names = builtin::names(t);
    let to = |m: &str| {
        debug_assert!(names.contains(&m), "{t} has no method {m}");
        Some(Habit { hint: format!("in X this is written `{m}()`"), replace: Some(m.to_string()) })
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
        return say("leave it out and use the value directly: assignment copies; only a value stored into a field of a strand needs `copy(value)`");
    }
    match t {
        Ty::List(_) => match low {
            "length" | "size" | "len" | "count" if !call || low != "count" => to("len"),
            "append" | "add" | "push_back" | "enqueue" => to("push"),
            "add_all" | "append_all" | "push_all" | "extend_from_slice" => to("extend"),
            "concat" => say("write `collections.concat(a: xs, b: ys)` (`use std.collections`); to add to `xs` itself write `xs.extend(ys)`"),
            "sublist" | "sub_list" | "subarray" => to("slice"),
            "index_of" | "index" | "find_index" | "indexof" => say("to find the position write `xs.position(|x| x == value)`, which returns `Option[I64]`"),
            "includes" | "include" | "has" | "contains_item" => to("contains"),
            "join" => say("write `text.join(parts: xs, sep: \",\")`, with `use std.text` at the top of the file"),
            "sort" => say("write `set xs = xs.sorted()`: `sorted` returns a new list"),
            "sort_by" | "sort_by_key" | "order_by" => say("write `set xs = xs.sorted_by(|x| x.field)`, which returns a new list"),
            "sort_with" | "sort_func" | "sort_unstable_by" | "sorted_by_cmp" => say("write `set xs = xs.sorted_with(|a, b| a < b)`: it returns a new list"),
            "sort_descending" | "sorted_desc" => say("write `xs.sorted().reversed()`"),
            "reverse" => say("write `set xs = xs.reversed()`, which returns a new list"),
            "for_each" | "each" | "foreach" => say("write `for x in xs {`"),
            "reduce" | "inject" | "aggregate" => say("write `xs.fold(start: initial, f: |sum, x| sum + x)`"),
            "with_index" | "each_with_index" | "entries" | "indexed" => to("enumerate"),
            "chunk" | "chunked" | "batched" | "each_slice" => to("chunks"),
            "windowed" | "sliding" | "each_cons" => to("windows"),
            "bsearch" => to("binary_search"),
            "at" | "nth" | "get_or_none" | "element_at" => to("get"),
            "pop_front" | "shift" | "popleft" | "remove_first" | "dequeue" => say("write `xs.remove(0)`, which returns an `Option`"),
            "unshift" | "push_front" | "prepend" | "appendleft" => say("write `xs.insert(index: 0, item: value)`"),
            "remove_at" | "delete" | "delete_at" | "splice" | "del" | "swap_remove" => say("to remove item i write `xs.remove(i)`; to remove by a condition `set xs = xs.filter(|x| condition_to_keep)`"),
            "retain" | "remove_if" | "remove_all" | "where" | "select" | "reject" => say("write `set xs = xs.filter(|x| condition_to_keep)`, which returns a new list"),
            "empty" => to("is_empty"),
            "head" => to("first"),
            "tail" | "rest" => say("to drop the first item write `xs.skip(1)`"),
            "limit" => to("take"),
            "drop" => to("skip"),
            "avg" | "average" | "mean" => say("there is no average: divide `xs.sum()` by the number of items, after checking that the list is not empty"),
            "distinct" | "dedup" | "uniq" => to("unique"),
            "zip" => say("write `collections.zip(left: xs, right: ys)`, with `use std.collections` at the top of the file"),
            "some" | "exists" | "any_match" => to("any"),
            "every" | "all_match" => to("all"),
            "compact_map" | "map_not_null" => to("filter_map"),
            "flatten" | "flat" => say("write `xs.flat_map(|x| x)`"),
            "find_first" => to("find"),
            "shuffle" | "sample" | "choice" => say("for random numbers use `std.random`: `var r = random.seeded(random.system_seed())`, then its methods"),
            _ => None,
        },
        Ty::Map(..) => match low {
            "length" | "size" | "count" => to("len"),
            "set" | "put" | "add" | "store" | "upsert" => Some(Habit { hint: "write `m.insert(key: key, value: value)`, which replaces an existing one".into(), replace: Some("insert".into()) }),
            "get_or_default" | "get_or" | "setdefault" | "get_or_else" | "get_or_insert" => say("write `m.get(key).unwrap_or(default)`"),
            "has" | "contains_key" | "has_key" | "includes" | "exists" | "key_exists" => to("contains"),
            "delete" | "del" | "pop" | "erase" | "discard" | "unset" => to("remove"),
            "items" | "iteritems" | "entry_set" | "pairs" => to("entries"),
            "each" | "for_each" => say("write `for e in m.entries() {` and use `e.key` and `e.value`"),
            "transform_values" | "map" => to("map_values"),
            "entry" | "merge" | "compute_if_absent" | "and_modify" => say("write `m.update(key: k, start: 0, f: |n| n + 1)`"),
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
            "substring" | "substr" | "slice" | "sub" | "subsequence" => say("write `text.slice(s: s, start: a, end: b)`, with `use std.text` at the top of the file"),
            "index_of" | "find" | "index" | "search" | "position" => say("write `text.find(s: s, part: \"what to find\")`, which returns `Option[I64]`, with `use std.text` at the top of the file"),
            "replace" | "replace_all" | "gsub" | "replacen" => say("write `text.replace(s: s, old: \"old\", new: \"new\")`, with `use std.text` at the top of the file"),
            "parse" | "to_int" | "to_i" | "parse_int" | "to_integer" | "as_int" | "to_number" => say("write `text.parse_int(s)?`, or `text.parse_float(s)?` for a fraction, with `use std.text` at the top of the file"),
            "to_float" | "to_double" | "parse_float" | "to_f" => say("write `text.parse_float(s)?`, with `use std.text` at the top of the file"),
            "lines" | "splitlines" | "split_lines" => say("write `text.lines(s)`, with `use std.text` at the top of the file"),
            "repeat" | "times" => say("write `text.repeat(s: s, times: n)`, with `use std.text` at the top of the file"),
            "pad_start" | "pad_left" | "rjust" | "zfill" => say("write `text.pad_left(s: s, width: 8, fill: ' ')`, with `use std.text` at the top of the file"),
            "pad_end" | "pad_right" | "ljust" => say("write `text.pad_right(s: s, width: 8, fill: ' ')`, with `use std.text` at the top of the file"),
            "char_at" | "at" | "get" | "nth" => say("write character i as `s.chars()[i]`, or `s.chars().get(i)` if it may be out of range"),
            "split_whitespace" | "words" | "fields" => say("write `s.split(\" \").filter(|w| not w.is_empty())`"),
            "encode" | "to_bytes" | "as_bytes" | "get_bytes" => to("bytes"),
            "format" => say("to insert a value write `\"\\{n} in total\"`"),
            "reverse" | "reversed" => say("write `text.from_chars(s.chars().reversed())`, with `use std.text` at the top of the file"),
            "concat" | "append" | "push" | "push_str" => say("to append write `set s = s + \"more\"`; for many pieces collect them in a list, then use `text.join`"),
            "empty" | "is_blank" => to("is_empty"),
            "to_string" | "to_str" | "str" | "string" => say("it is already text, so use it directly"),
            "join" => say("write `text.join(parts: xs, sep: \",\")`, with `use std.text` at the top of the file"),
            "first" | "last" => say(format!("write `s.chars().{low}()`, which returns `Option[Char]`")),
            _ => None,
        },
        Ty::Bytes => match low {
            "length" | "size" | "count" => to("len"),
            "decode" | "to_string" | "to_str" | "as_str" | "string" => say("write `text.decode(b)`, which returns `none` if it is not UTF-8, with `use std.text` at the top of the file"),
            "to_list" | "to_vec" | "to_array" => to("list"),
            "hex" | "to_hex" => say("write `encode.hex(b)`, with `use std.encode` at the top of the file"),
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
            "sqrt" | "sin" | "cos" | "tan" | "ln" | "exp" | "log10" => say(format!("write `math.{low}(x)`, with `use std.math` at the top of the file")),
            "round" | "floor" | "ceil" | "trunc" => say(format!("write `{low}(x: value)?`, which returns a whole number")),
            "to_fixed" | "fixed" => say("write `text.fixed(x: value, digits: 2)`, with `use std.text` at the top of the file"),
            "to_int" | "as_int" | "int_value" | "to_i64" => say("to round a fraction write `round(x: value)?`; for another integer type `narrow[Type](x)?` or `widen(x)`"),
            "to_float" | "as_float" | "to_f64" | "to_double" => say("to turn a whole number into a fraction write `narrow[F64](x)?`"),
            "min" | "max" => say(format!("write `math.{low}(a: x, b: y)`, with `use std.math` at the top of the file")),
            "clamp" => say("write `math.clamp(x: x, lo: low, hi: high)`, with `use std.math` at the top of the file"),
            _ => None,
        },
        Ty::Opt(_) | Ty::Res(..) => {
            let opt = matches!(t, Ty::Opt(_));
            match low {
                "unwrap" | "expect" | "get" | "value" | "force" | "must" => say("to take the value inside: `value?` leaves the other case to the caller, `const v = value else { return ... }` handles it here, `value.unwrap_or(default)` uses a default"),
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
                    say(if opt { "tell the cases apart with `match`: `some(v) => ...`, `none => ...`" } else { "tell the cases apart with `match`: `ok(v) => ...`, `err(e) => ...`" })
                }
                _ => None,
            }
        }
        Ty::Duration => match low {
            "as_secs" | "seconds" | "as_millis" | "ms" | "millis" | "total_seconds" | "as_nanos" | "secs" => say("to get a number write `time.to_ns(d)`, which returns nanoseconds, with `use std.time` at the top of the file"),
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
