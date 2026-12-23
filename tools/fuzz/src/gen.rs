//! 种子和变法：同一个种子、同一个编号，得到同样的代码。

use std::path::{Path, PathBuf};

/// 很小的随机数生成器（splitmix64）。
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64, n: u64) -> Rng {
        let mut r = Rng(seed ^ n.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        r.next();
        r
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn pick<'a, T: ?Sized>(&mut self, all: &[&'a T]) -> &'a T {
        all[self.below(all.len())]
    }
}

/// 一个种子文件。`path` 在某个包里时，检查会连同整个包一起做。
pub struct Seed {
    pub path: PathBuf,
    pub text: String,
}

/// 仓库里所有的 X 代码：示例、标准库、测试用例、文档里的代码块。
pub fn seeds(root: &Path) -> Vec<Seed> {
    let mut files = vec![];
    for dir in ["spec", "std/x", "compiler", "runtime", "tests", "docs/manual", "skills"] {
        walk(&root.join(dir), &mut files);
    }
    files.sort();
    let mut out = vec![];
    for f in files {
        // 有几个用例故意不是 UTF-8。
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        if f.extension().is_some_and(|e| e == "x") {
            out.push(Seed { path: f, text });
            continue;
        }
        // 文档里的代码块。不属于任何包，路径是假的。
        let name = f.file_stem().unwrap_or_default().to_string_lossy().replace('-', "_").to_lowercase();
        for (i, block) in text.replace("\r\n", "\n").split("\n```x").skip(1).enumerate() {
            let Some((head, rest)) = block.split_once('\n') else { continue };
            let Some((code, _)) = rest.split_once("\n```") else { continue };
            let test = if head.contains("_test") || code.contains("\ntest \"") || code.starts_with("test \"") { "_test" } else { "" };
            let path = root.join("target/fuzz/doc").join(format!("{name}_{i}{test}.x"));
            out.push(Seed { path, text: format!("{code}\n") });
        }
    }
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(all) = std::fs::read_dir(dir) else { return };
    for e in all.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target" && n != "out") {
                walk(&p, out);
            }
        } else if p.extension().is_some_and(|e| e == "x" || e == "md") {
            out.push(p);
        }
    }
}

const TYPES: &[&str] = &[
    "Bool", "I8", "I16", "I32", "I64", "U8", "U16", "U32", "U64", "F32", "F64", "Char", "String", "Bytes", "Unit", "Duration", "Tokens", "List", "Map", "Option", "Result", "RangeErr",
    "OverBudget", "Preview", "Self",
];
const OPS: &[&str] = &[
    "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "=", "->", "=>", "..", "..=", ".", ",", ":", "?", "|", "@", "(", ")", "[", "]", "{", "}", "\"", "\\{", "\\", "///", "//", ";", "&",
    "$", "#", "'", "`", "!",
];
const WORDS: &[&str] = &[
    "ok", "err", "some", "none", "self", "len", "push", "get", "map", "filter", "unwrap_or", "is_empty", "insert", "contains", "sorted", "fold", "keys", "values", "slice", "bytes", "chars",
    "log", "copy", "round", "abs", "min", "max", "to_string", "retire", "shared", "native", "allow", "remote", "use std.json\n", "use std.text\n", "use std.time\n", "use std.net\n",
    "use std.testing\n", "std.math", "e", "x", "_",
];
const NUMBERS: &[&str] = &[
    "0", "1", "2", "7", "127", "128", "255", "256", "65535", "65536", "2147483647", "2147483648", "4294967296", "9223372036854775807", "9223372036854775808", "18446744073709551615",
    "18446744073709551616", "340282366920938463463374607431768211456", "0.0", "1.5", "1e308", "1e309", "1e-400", "0x", "0xff", "0xffffffffffffffff", "0b2", "1_000", "1__0", "1_", "00", "9e99999",
    "3ms", "5m", "9223372036854775807s", "300000d", "1ns", "4tok", "0.1s", "1h", "99999999999999999999h",
];
const ODD: &[&str] = &["\0", "\r", "\r\n", "\t", "\u{feff}", "\u{2028}", "\u{85}", "\u{301}", "😀", "，", "“", "é", "\u{200b}", "\u{7f}", "\u{1b}", "名", "\u{10ffff}", "　", "\u{202e}"];

/// 切成记号。只求切得开、拼起来和原来一样，不懂语法。字符串里面也切，这样插值也会被改到。
pub fn split(text: &str) -> Vec<String> {
    let kind = |c: char| match c {
        '\n' => 0,
        c if c.is_alphanumeric() || c == '_' => 1,
        c if c.is_whitespace() => 2,
        _ => 3,
    };
    let mut out: Vec<String> = vec![];
    let mut last = 0;
    for c in text.chars() {
        let k = kind(c);
        let pair = out.last().is_some_and(|t| {
            let s = format!("{t}{c}");
            ["->", "=>", "==", "!=", "<=", ">=", "..", "..=", "//", "///", "\\{"].contains(&s.as_str())
        });
        if !out.is_empty() && (k == last && (k == 1 || k == 2) || k == 3 && pair) {
            out.last_mut().unwrap().push(c);
        } else {
            out.push(c.to_string());
        }
        last = k;
    }
    out
}

fn blank(t: &str) -> bool {
    t.chars().all(char::is_whitespace)
}

/// 一个例子最多这么多字节。
const MAX_LEN: usize = 200_000;

/// `len` 个字节的一段最多重复几次。重复过的再重复，不管住的话会有几个 GB。
fn fit(len: usize, times: usize) -> usize {
    times.min(MAX_LEN / len.max(1))
}

/// 第 `n` 个例子：选一个种子文件，改一处到几处。
pub fn case(seeds: &[Seed], seed: u64, n: u64) -> Seed {
    let mut r = Rng::new(seed, n);
    let from = &seeds[r.below(seeds.len())];
    let mut toks = split(&from.text);
    // 一多半只改一小处：这样常常还能通过检查，走到后面的降级和代码生成。
    let mild = r.below(5) < 3;
    let times = if mild { 1 + r.below(2) } else { 1 + r.below(5) };
    for _ in 0..times {
        if mild {
            small(&mut toks, &mut r);
        } else {
            large(&mut toks, seeds, &mut r);
        }
    }
    let mut text: String = toks.concat();
    // 重复几次以后可能有好几兆，那样只是慢，看不出别的。
    if text.len() > MAX_LEN {
        text.truncate((0..=MAX_LEN).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0));
    }
    match r.below(40) {
        0 => text = text.replace("\r\n", "\n").replace('\n', "\r\n"),
        1 => text = text.replace('\n', "\r"),
        2 => text = format!("\u{feff}{text}"),
        3 => text.truncate((0..=text.len()).rev().find(|i| text.is_char_boundary(*i) && *i <= text.len() / 2).unwrap_or(0)),
        4 => text = text.trim_end().to_string(),
        _ => {}
    }
    Seed { path: from.path.clone(), text }
}

/// 不是空白的一个记号。
fn spot(toks: &[String], r: &mut Rng) -> usize {
    for _ in 0..20 {
        let i = r.below(toks.len());
        if toks.get(i).is_some_and(|t| !blank(t)) {
            return i;
        }
    }
    0
}

/// 换成同一类的东西：类型换类型，名字换名字，数字换数字，符号换符号。
fn small(toks: &mut Vec<String>, r: &mut Rng) {
    if toks.is_empty() {
        return;
    }
    let i = spot(toks, r);
    let first = toks[i].chars().next().unwrap_or(' ');
    let upper = |t: &str| t.chars().next().is_some_and(char::is_uppercase);
    let lower = |t: &str| t.chars().next().is_some_and(|c| c.is_lowercase() || c == '_');
    let same = |toks: &[String], r: &mut Rng, f: &dyn Fn(&str) -> bool| {
        let all: Vec<&String> = toks.iter().filter(|t| f(t)).collect();
        all[r.below(all.len())].clone()
    };
    toks[i] = if first.is_ascii_digit() {
        r.pick(NUMBERS).to_string()
    } else if upper(&toks[i]) {
        if r.below(2) == 0 { r.pick(TYPES).to_string() } else { same(toks, r, &upper) }
    } else if lower(&toks[i]) {
        match r.below(8) {
            0 => r.pick(x_syntax::token::Kw::ALL).to_string(),
            1 => r.pick(WORDS).to_string(),
            _ => same(toks, r, &lower),
        }
    } else {
        match r.below(4) {
            0 => String::new(),
            1 => toks[i].repeat(2),
            _ => r.pick(OPS).to_string(),
        }
    };
}

fn any(r: &mut Rng) -> String {
    let all = [TYPES, OPS, WORDS, NUMBERS, ODD, x_syntax::token::Kw::ALL];
    let group = all[r.below(all.len())];
    let s = r.pick(group);
    if r.below(3) == 0 { format!(" {s} ") } else { s.to_string() }
}

fn large(toks: &mut Vec<String>, seeds: &[Seed], r: &mut Rng) {
    if toks.is_empty() {
        toks.push(any(r));
        return;
    }
    let i = spot(toks, r);
    let len = [1, 1, 2, 3, 8, 40, 300][r.below(7)];
    let end = (i + len).min(toks.len());
    match r.below(16) {
        0 | 1 => drop(toks.drain(i..end)),
        2 => {
            let copy = toks[i..end].to_vec();
            toks.splice(i..i, copy);
        }
        3 => {
            let j = spot(toks, r);
            toks.swap(i, j);
        }
        4 | 5 => {
            let t = any(r);
            toks.insert(i, t);
        }
        6 => toks[i] = any(r),
        // 把一段挪到别处。
        7 => {
            let part: Vec<String> = toks.drain(i..end).collect();
            let j = r.below(toks.len() + 1);
            toks.splice(j..j, part);
        }
        // 从别的文件接一段进来：几行，或者整个文件。
        8 | 9 => {
            let other = &seeds[r.below(seeds.len())].text;
            let lines: Vec<&str> = other.split_inclusive('\n').collect();
            let a = r.below(lines.len());
            let b = if r.below(3) == 0 { lines.len() } else { (a + 1 + r.below(12)).min(lines.len()) };
            let part = split(&lines[a..b].concat());
            let at = (0..=i).rev().find(|k| *k == 0 || toks[*k - 1] == "\n").unwrap_or(0);
            toks.splice(at..at, part);
        }
        10 => small(toks, r),
        // 很深的嵌套。
        11 | 12 => {
            let deep = [2, 5, 30, 200, 1000, 5000][r.below(6)];
            let (open, close) = *r.pick(&[
                &("(", ")"),
                &("[", "]"),
                &("{", "}"),
                &("List[", "]"),
                &("Option[", "]"),
                &("some(", ")"),
                &("not ", ""),
                &("-", ""),
                &("|a| ", ""),
                &("(1 + ", ")"),
                &("\"\\{", "}\""),
                &("if true {\n", "\n}\n"),
                &("while true {\n", "\n}\n"),
                &("match x {\n_ => {\n", "\n}\n}\n"),
                &("if a { } else ", ""),
                &("together {\n", "\n}\n"),
                &("hold a = ", ""),
                &("a.", ""),
                &("f(", ")"),
                &("fn() -> ", ""),
            ]);
            let deep = fit(open.len() + close.len(), deep);
            toks.insert(end, close.repeat(deep));
            toks.insert(i, open.repeat(deep));
        }
        // 很长的一行。
        13 => {
            let many = [10, 300, 3000][r.below(3)];
            let part = *r.pick(&[&" + 1", &", 1", &".len()", &"?", &" and true", &"a", &" == 1", &"[0]", &"1", &"\\{1}", &" | none", &"\\n", &"()"]);
            toks.insert(end, part.repeat(fit(part.len(), many)));
        }
        // 同样的几行重复很多次。
        14 => {
            let a = (0..=i).rev().find(|k| *k == 0 || toks[*k - 1] == "\n").unwrap_or(0);
            let b = (i..toks.len()).find(|k| toks[*k] == "\n").map_or(toks.len(), |k| k + 1);
            let line = toks[a..b].concat();
            let times = [2, 20, 400][r.below(3)];
            toks.insert(a, line.repeat(fit(line.len(), times)));
        }
        _ => toks[i] = r.pick(ODD).to_string(),
    }
}

/// 不是 UTF-8 的字节也要试：改几个字节，不管改成什么。
pub fn bytes(text: &str, r: &mut Rng) -> Vec<u8> {
    let mut b = text.as_bytes().to_vec();
    for _ in 0..1 + r.below(4) {
        let i = r.below(b.len() + 1);
        let v = [0, 0x80, 0xc3, 0xff, 0xed, 0xf4, b'\r', b'"'][r.below(8)];
        if i < b.len() && r.below(2) == 0 {
            b[i] = v;
        } else {
            b.insert(i, v);
        }
    }
    b
}
