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
                    None => return Err((col, "字符串没有结束".into())),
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
            return Err((col, format!("不认识的字符 `{c}`")));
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
            diags.push(err(line_no, 1, "包清单里不能有制表符").hint("用空格代替制表符"));
            continue;
        }
        if trimmed.starts_with("///") {
            if !seen_pack_line {
                diags.push(err(line_no, 1, "文档注释要写在 `pack` 那一行的后面"));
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
                    diags.push(err(line_no, col_of(1), "`pack` 只能写一次"));
                    continue;
                }
                seen_pack_line = true;
                if !deps.is_empty() {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        "`pack` 必须写在第一行（注释和空行除外）",
                    ));
                }
                let Some(name) = word(1) else {
                    diags.push(err(
                        line_no,
                        col_of(1),
                        "`pack` 后面要写包名，例如 `pack photo_tools @1.0.0`",
                    ));
                    continue;
                };
                if !is_snake(name) {
                    diags.push(err(
                        line_no,
                        col_of(toks[1].1),
                        format!("包名 `{name}` 必须是 snake_case"),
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
                        "包的版本号要写成 `@主.次.修订`，例如 `@1.4.0`",
                    ));
                    continue;
                };
                if toks.len() > 4 {
                    diags.push(err(line_no, col_of(toks[4].1), "`pack` 这一行多写了东西"));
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
                        format!("`{kind}` 要写在 `pack` 那一行的后面"),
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
                        "`depend` 要写在 `pack` 那一行的后面",
                    ));
                }
                match parse_depend(&toks, line_no) {
                    Ok(d) => {
                        if deps.iter().any(|x| x.name == d.name) {
                            diags.push(err(
                                line_no,
                                col_of(toks[1].1),
                                format!("依赖 `{}` 写了两次", d.name),
                            ));
                        } else if head.as_ref().is_some_and(|(n, _)| *n == d.name) {
                            diags.push(err(
                                line_no,
                                col_of(toks[1].1),
                                format!("包不能依赖它自己 `{}`", d.name),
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
                    err(line_no, col_of(1), "看不懂这一行")
                        .hint("包清单里只能写 `pack`、`depend`、`allow net`、`allow key`、`listen`、`start`、`///` 文档注释和 `//` 注释"),
                );
            }
        }
    }
    if !seen_pack_line {
        diags.push(err(1, 1, "包清单缺少 `pack` 那一行").hint("第一行写 `pack 包名 @1.0.0`"));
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
    let name = word(1).ok_or((1, "`depend` 后面要写依赖的包名".to_string()))?;
    if !is_snake(name) {
        return Err((col(1), format!("包名 `{name}` 必须是 snake_case")));
    }
    let mut i = 2;
    let mut req = None;
    if matches!(toks.get(i), Some((Tok::At, _))) {
        let text = word(i + 1).ok_or((col(i), "`@` 后面要写版本要求，例如 `@2.1`".to_string()))?;
        let parts = parse_nums(text)
            .filter(|p| (1..=3).contains(&p.len()))
            .ok_or((
                col(i + 1),
                format!("版本要求 `{text}` 的格式不对，应为 `主[.次[.修订]]`"),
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
            "这里应该写 `from path \"...\"` 或 `from git \"...\"`".into(),
        ));
    }
    let kind = word(i + 1);
    let target = match toks.get(i + 2) {
        Some((Tok::Str(s), _)) => s.clone(),
        _ => {
            return Err((
                col(i + 2),
                "`from path` / `from git` 后面要写一个带引号的字符串".into(),
            ))
        }
    };
    let mut revision = Revision::Head;
    let source = match kind {
        Some("path") => {
            if toks.len() > i + 3 {
                return Err((col(i + 3), "本地路径依赖后面不能再写别的".into()));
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
                        _ => return Err((col(i + 3), "未知的 git 选择器".into())),
                    };
                }
                _ => {
                    return Err((
                        col(i + 3),
                        "git 依赖后面只能写 `tag`、`rev` 或 `branch` 加一个字符串".into(),
                    ))
                }
            }
            Source::Git(target)
        }
        _ => return Err((col(i + 1), "`from` 后面只能是 `path` 或 `git`".into())),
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
    let usage = "需要 `allow net \"模式\" [for 包名]` 或 `allow key \"名字\" [for 包名]`";
    let [_, (Tok::Word(kind), at), (Tok::Str(text), col), tail @ ..] = toks else {
        return Err((1, usage.into()));
    };
    let what = match kind.as_str() {
        "net" => {
            x_xir::check_net_pattern(text).map_err(|why| (*col, format!("网络模式有误，{why}")))?;
            "网络模式"
        }
        "key" => {
            x_xir::check_key_name(text).map_err(|why| (*col, format!("key 的名字有误，{why}")))?;
            "key 的名字"
        }
        _ => return Err((*at, "`allow` 后面应写 `net` 或 `key`".into())),
    };
    let to = match tail {
        [] => None,
        [(Tok::Word(k), _), (Tok::Word(name), _)]
            if k == "for" && is_snake(name) && ident(name) =>
        {
            Some(name.clone())
        }
        _ => return Err((tail[0].1, format!("{what}后面只能写 `for 包名`"))),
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
        return Err((1, "需要 `listen \"地址\" to 线名.键`".into()));
    };
    x_xir::check_listen_addr(addr).map_err(|why| (*col, format!("监听地址有误，{why}")))?;
    if to != "to" {
        return Err((toks[2].1, "监听地址后面应写 `to`".into()));
    }
    let (strand, key) = dotted(target).ok_or_else(|| {
        (
            target.first().map_or(1, |t| t.1),
            "要写一个 `线名.键`".to_string(),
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
