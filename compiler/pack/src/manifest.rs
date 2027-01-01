//! 包清单 `x.pack` 的读取（spec/grammar.md 第 8 节）。
//!
//! 从 M2 的清单解析器迁入，保留诊断和位置，并把 Git 选择器传给 T2。

use x_syntax::Diag;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl std::fmt::Display for SemVer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// `depend` 后面的版本要求，例如 `@2.1`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerReq {
    pub parts: Vec<u64>,
    pub text: String,
}

impl VerReq {
    /// 主版本号相同，并且不低于要求的版本；主版本号是 0 时，次版本号也必须相同（spec/modules.md 1.4）。
    pub fn accepts(&self, v: SemVer) -> bool {
        let want = SemVer {
            major: self.parts[0],
            minor: self.parts.get(1).copied().unwrap_or(0),
            patch: self.parts.get(2).copied().unwrap_or(0),
        };
        if v.major != want.major {
            return false;
        }
        if want.major == 0 && self.parts.len() >= 2 && v.minor != want.minor {
            return false;
        }
        v >= want
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Path(String),
    Git(String),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Revision {
    #[default]
    Head,
    Tag(String),
    Branch(String),
    Rev(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Depend {
    pub name: String,
    pub req: Option<VerReq>,
    pub source: Source,
    pub revision: Revision,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allow {
    pub pattern: String,
    pub to: Option<String>,
    pub line: u32,
}

/// `allow key "名字" [for 包名]`：包要用宿主保管的哪个 key。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowKey {
    pub name: String,
    pub to: Option<String>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listen {
    pub addr: String,
    pub strand: String,
    pub key: String,
    pub line: u32,
}

/// `start 线名.工具`：这个包是命令行程序，从哪个工具开始（spec/run.md 第 3 节）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub strand: String,
    pub tool: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub name: String,
    pub version: SemVer,
    pub deps: Vec<Depend>,
    pub allows: Vec<Allow>,
    pub keys: Vec<AllowKey>,
    pub listens: Vec<Listen>,
    /// 目标对不对由 `x_sema` 检查，这里只看写法。
    pub start: Option<Start>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Str(String),
    At,
}

fn tokens(line: &str) -> Result<Vec<(Tok, u32)>, (u32, String)> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let col = i as u32 + 1;
        if c == ' ' {
            i += 1;
        } else if c == '@' {
            out.push((Tok::At, col));
            i += 1;
        } else if c == '"' {
            i += 1;
            let mut s = String::new();
            loop {
                match chars.get(i) {
                    None => return Err((col, "unterminated string".into())),
                    Some('"') => {
                        i += 1;
                        break;
                    }
                    Some('\\') if matches!(chars.get(i + 1), Some('"' | '\\')) => {
                        s.push(chars[i + 1]);
                        i += 2;
                    }
                    Some(&x) => {
                        s.push(x);
                        i += 1;
                    }
                }
            }
            out.push((Tok::Str(s), col));
        } else if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            let mut s = String::new();
            while let Some(&x) = chars
                .get(i)
                .filter(|x| x.is_ascii_alphanumeric() || **x == '_' || **x == '.')
            {
                s.push(x);
                i += 1;
            }
            out.push((Tok::Word(s), col));
        } else {
            return Err((col, format!("unknown character `{c}`")));
        }
    }
    Ok(out)
}

fn is_snake(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn parse_nums(s: &str) -> Option<Vec<u64>> {
    s.split('.')
        .map(|p| {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                p.parse().ok()
            }
        })
        .collect()
}

fn err(line: u32, col: u32, msg: impl Into<String>) -> Diag {
    Diag::new("X0150", line, col, msg)
}

/// 读取包清单。出错时尽量继续读，返回能读出的部分和诊断。
pub fn parse(src: &str) -> (Option<Pack>, Vec<Diag>) {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut diags = Vec::new();
    let mut head: Option<(String, SemVer)> = None;
    let mut deps: Vec<Depend> = Vec::new();
    let mut allows = Vec::new();
    let mut keys = Vec::new();
    let mut listens = Vec::new();
    let mut start: Option<Start> = None;
    let mut seen_pack_line = false;
    for (n, raw) in src.lines().enumerate() {
        let line_no = n as u32 + 1;
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = line.trim_start_matches(' ');
        if trimmed.is_empty()
            || (trimmed.starts_with("//") && !trimmed.starts_with("///"))
            || trimmed.starts_with("////")
        {
            continue;
        }
        if line.contains('\t') {
            diags.push(
                err(line_no, 1, "tabs are not allowed in a manifest")
                    .hint("use spaces instead of tabs"),
            );
            continue;
        }
        if trimmed.starts_with("///") {
            if !seen_pack_line {
                diags.push(err(
                    line_no,
                    1,
                    "a doc comment must come after the `pack` line",
                ));
            }
            continue;
        }
        let toks = match tokens(trimmed) {
            Ok(t) => t,
            Err((col, msg)) => {
                diags.push(err(line_no, col + (line.len() - trimmed.len()) as u32, msg));
                continue;
            }
        };
        let indent = (line.chars().count() - trimmed.chars().count()) as u32;
        let col_of = |c: u32| c + indent;
        let word = |i: usize| match toks.get(i) {
            Some((Tok::Word(w), _)) => Some(w.as_str()),
            _ => None,
        };
        match word(0) {
            Some("pack") => {
                if seen_pack_line {
                    diags.push(err(line_no, col_of(1), "`pack` can only be written once"));
                    continue;
                }
                seen_pack_line = true;
                if !deps.is_empty() {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        "`pack` must be the first line, except for comments and blank lines",
                    ));
                }
                let Some(name) = word(1) else {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        "expected a package name after `pack`, such as `pack photo_tools @1.0.0`",
                    ));
                    continue;
                };
                if !is_snake(name) {
                    diags.push(err(
                        line_no,
                        col_of(toks[1].1),
                        format!("package name `{name}` must be snake_case"),
                    ));
                }
                let ver = match (toks.get(2), word(3)) {
                    (Some((Tok::At, _)), Some(v)) => parse_nums(v).filter(|p| p.len() == 3),
                    _ => None,
                };
                let Some(ver) = ver else {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        "write the package version as `@major.minor.patch`, such as `@1.4.0`",
                    ));
                    continue;
                };
                if toks.len() > 4 {
                    diags.push(err(
                        line_no,
                        col_of(toks[4].1),
                        "unexpected text at the end of the `pack` line",
                    ));
                }
                head = Some((
                    name.to_string(),
                    SemVer {
                        major: ver[0],
                        minor: ver[1],
                        patch: ver[2],
                    },
                ));
            }
            Some(kind @ ("allow" | "listen" | "start")) => {
                if !seen_pack_line {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        format!("`{kind}` must come after the `pack` line"),
                    ));
                }
                if kind == "allow" {
                    match parse_allow(&toks, line_no) {
                        Ok(Grant::Net(a)) => allows.push(a),
                        Ok(Grant::Key(k)) => keys.push(k),
                        Err((col, msg)) => diags.push(err(line_no, col_of(col), msg)),
                    }
                } else if kind == "start" {
                    match parse_start(&toks, line_no) {
                        Ok(_) if start.is_some() => diags.push(
                            Diag::new(
                                "X0484",
                                line_no,
                                col_of(1),
                                "`start` can only be written once",
                            )
                            .hint("keep one `start` line"),
                        ),
                        Ok(s) => start = Some(s),
                        Err((col, msg)) => diags.push(err(line_no, col_of(col), msg)),
                    }
                } else {
                    match parse_listen(&toks, line_no) {
                        Ok(l) => listens.push(l),
                        Err((col, msg)) => diags.push(err(line_no, col_of(col), msg)),
                    }
                }
            }
            Some("depend") => {
                if !seen_pack_line {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        "`depend` must come after the `pack` line",
                    ));
                }
                match parse_depend(&toks, line_no) {
                    Ok(d) => {
                        if deps.iter().any(|x| x.name == d.name) {
                            diags.push(err(
                                line_no,
                                col_of(toks[1].1),
                                format!("dependency `{}` is written twice", d.name),
                            ));
                        } else if head.as_ref().is_some_and(|(n, _)| *n == d.name) {
                            diags.push(err(
                                line_no,
                                col_of(toks[1].1),
                                format!("package `{}` cannot depend on itself", d.name),
                            ));
                        } else {
                            deps.push(d);
                        }
                    }
                    Err((col, msg)) => diags.push(err(line_no, col_of(col), msg)),
                }
            }
            _ => {
                diags.push(
                    err(line_no, col_of(1), "cannot understand this line")
                        .hint("a manifest can only have `pack`, `depend`, `allow net`, `allow key`, `listen`, `start`, `///` doc comments and `//` comments"),
                );
            }
        }
    }
    if !seen_pack_line {
        diags.push(
            err(1, 1, "the manifest has no `pack` line")
                .hint("write `pack name @1.0.0` on the first line"),
        );
    }
    let pack = head.map(|(name, version)| Pack {
        name,
        version,
        deps,
        allows,
        keys,
        listens,
        start,
    });
    (pack, diags)
}

fn parse_depend(toks: &[(Tok, u32)], line: u32) -> Result<Depend, (u32, String)> {
    let word = |i: usize| match toks.get(i) {
        Some((Tok::Word(w), _)) => Some(w.as_str()),
        _ => None,
    };
    let col = |i: usize| toks.get(i).map_or(1, |t| t.1);
    let name = word(1).ok_or((1, "expected a package name after `depend`".to_string()))?;
    if !is_snake(name) {
        return Err((col(1), format!("package name `{name}` must be snake_case")));
    }
    let mut i = 2;
    let mut req = None;
    if matches!(toks.get(i), Some((Tok::At, _))) {
        let text = word(i + 1).ok_or((
            col(i),
            "expected a version after `@`, such as `@2.1`".to_string(),
        ))?;
        let parts = parse_nums(text)
            .filter(|p| (1..=3).contains(&p.len()))
            .ok_or((
                col(i + 1),
                format!("invalid version `{text}`; write `major[.minor[.patch]]`"),
            ))?;
        req = Some(VerReq {
            parts,
            text: text.to_string(),
        });
        i += 2;
    }
    if word(i) != Some("from") {
        return Err((
            col(i),
            "expected `from path \"...\"` or `from git \"...\"`".into(),
        ));
    }
    let kind = word(i + 1);
    let target = match toks.get(i + 2) {
        Some((Tok::Str(s), _)) => s.clone(),
        _ => {
            return Err((
                col(i + 2),
                "expected a quoted string after `from path` or `from git`".into(),
            ))
        }
    };
    let mut revision = Revision::Head;
    let source =
        match kind {
            Some("path") => {
                if toks.len() > i + 3 {
                    return Err((
                        col(i + 3),
                        "unexpected text after a local path dependency".into(),
                    ));
                }
                Source::Path(target)
            }
            Some("git") => {
                let rest = &toks[i + 3..];
                match rest {
                    [] => {}
                    [(Tok::Word(k), _), (Tok::Str(s), _)] if !s.is_empty() => {
                        revision = match k.as_str() {
                            "tag" => Revision::Tag(s.clone()),
                            "branch" => Revision::Branch(s.clone()),
                            "rev" => Revision::Rev(s.clone()),
                            _ => return Err((col(i + 3), "unknown git selector".into())),
                        };
                    }
                    _ => return Err((
                        col(i + 3),
                        "a git dependency can only end with `tag`, `rev` or `branch` and a string"
                            .into(),
                    )),
                }
                Source::Git(target)
            }
            _ => return Err((col(i + 1), "expected `path` or `git` after `from`".into())),
        };
    Ok(Depend {
        name: name.to_string(),
        req,
        source,
        revision,
        line,
    })
}

/// `allow` 的一行：网络范围，或者由宿主保管的 key。
enum Grant {
    Net(Allow),
    Key(AllowKey),
}

fn parse_allow(toks: &[(Tok, u32)], line: u32) -> Result<Grant, (u32, String)> {
    let usage =
        "expected `allow net \"pattern\" [for package]` or `allow key \"name\" [for package]`";
    let [_, (Tok::Word(kind), at), (Tok::Str(text), col), tail @ ..] = toks else {
        return Err((1, usage.into()));
    };
    let what = match kind.as_str() {
        "net" => {
            x_xir::check_net_pattern(text)
                .map_err(|why| (*col, format!("invalid network pattern: {why}")))?;
            "the network pattern"
        }
        "key" => {
            x_xir::check_key_name(text)
                .map_err(|why| (*col, format!("invalid key name: {why}")))?;
            "the key name"
        }
        _ => return Err((*at, "expected `net` or `key` after `allow`".into())),
    };
    let to = match tail {
        [] => None,
        [(Tok::Word(k), _), (Tok::Word(name), _)]
            if k == "for" && is_snake(name) && ident(name) =>
        {
            Some(name.clone())
        }
        _ => {
            return Err((
                tail[0].1,
                format!("only `for package` can come after {what}"),
            ))
        }
    };
    let text = text.clone();
    Ok(match kind.as_str() {
        "net" => Grant::Net(Allow {
            pattern: text,
            to,
            line,
        }),
        _ => Grant::Key(AllowKey {
            name: text,
            to,
            line,
        }),
    })
}

fn ident(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && x_syntax::token::Kw::from_str(name).is_none()
}

fn parse_listen(toks: &[(Tok, u32)], line: u32) -> Result<Listen, (u32, String)> {
    let [_, (Tok::Str(addr), col), (Tok::Word(to), _), target @ ..] = toks else {
        return Err((1, "expected `listen \"address\" to Strand.key`".into()));
    };
    x_xir::check_listen_addr(addr)
        .map_err(|why| (*col, format!("invalid listen address: {why}")))?;
    if to != "to" {
        return Err((toks[2].1, "expected `to` after the listen address".into()));
    }
    let (strand, key) = dotted(target).ok_or_else(|| {
        (
            target.first().map_or(1, |t| t.1),
            "expected one `Strand.key`".to_string(),
        )
    })?;
    Ok(Listen {
        addr: addr.clone(),
        strand,
        key,
        line,
    })
}

fn parse_start(toks: &[(Tok, u32)], line: u32) -> Result<Start, (u32, String)> {
    let (strand, tool) = dotted(&toks[1..]).ok_or_else(|| {
        (
            toks.get(1).map_or(1, |t| t.1),
            "expected `start Strand.tool`, such as `start Main.main`".to_string(),
        )
    })?;
    Ok(Start { strand, tool, line })
}

/// 行末的 `名字.名字`。
/// 版本号和带点的名字共用 Word。允许点号两侧留空格，不能拼接相邻的标识符。
fn dotted(toks: &[(Tok, u32)]) -> Option<(String, String)> {
    let mut path = String::new();
    for (tok, _) in toks {
        let Tok::Word(w) = tok else {
            return None;
        };
        if !path.is_empty() && !path.ends_with('.') && !w.starts_with('.') {
            return None;
        }
        path.push_str(w);
    }
    let (a, b) = path.split_once('.')?;
    (ident(a) && ident(b)).then(|| (a.into(), b.into()))
}
