//! 看一条命令会运行哪些程序、写哪些文件，不运行它。
pub mod cmd;
#[cfg_attr(windows, allow(dead_code))]
pub mod sh;

/// 命令里的一个词。
#[derive(Clone, Debug, PartialEq)]
pub enum Word {
    Text(String),
    /// PowerShell 的参数名，不带前面的 `-`。
    #[cfg_attr(not(windows), allow(dead_code))]
    Flag(String),
    /// 脚本块，里面的命令另外列出来。
    #[cfg_attr(not(windows), allow(dead_code))]
    Block,
    /// 运行时才知道是什么，留着原文。
    Unknown(String),
}

#[derive(Debug, Default)]
pub struct Parsed {
    /// 写法不对，不会运行。
    pub error: Option<String>,
    /// 运行的命令，第一个词是名字。
    pub calls: Vec<Vec<Word>>,
    pub methods: Vec<Method>,
    /// 输出重定向到的文件。
    pub writes: Vec<Word>,
}

/// 调用 .NET 的方法。
#[derive(Debug)]
pub struct Method {
    pub on: String,
    pub name: String,
    pub args: Vec<Word>,
}

impl Word {
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            _ => None,
        }
    }
    /// 一段文字，里面可能还有没展开的变量。只要最后一段路径是写明的，就够认出是什么程序。
    pub fn of(text: String) -> Self {
        let last = text.rsplit(['/', '\\']).next().unwrap_or_default();
        if last.contains('$') || last.contains('`') {
            Self::Unknown(text)
        } else {
            Self::Text(text)
        }
    }
}

#[cfg(windows)]
pub fn parse(command: &str) -> Result<Parsed, String> {
    let word = |field: &str| {
        let mut chars = field.chars();
        let kind = chars.next();
        let rest = chars.as_str().to_owned();
        match kind {
            Some('=') => Word::of(rest),
            Some('-') => Word::Flag(rest),
            Some('{') => Word::Block,
            _ => Word::Unknown(rest),
        }
    };
    let mut parsed = Parsed::default();
    let text = crate::system::parse(command)?;
    for record in text.split_terminator('\u{1e}') {
        let fields: Vec<_> = record.split('\u{1f}').collect();
        match fields[..] {
            ["E", line, why] => parsed.error = Some(format!("line {line}: {why}")),
            ["C", ref words @ ..] => parsed.calls.push(words.iter().map(|w| word(w)).collect()),
            ["M", on, name, ref args @ ..] => parsed.methods.push(Method {
                on: on.to_lowercase(),
                name: name.to_lowercase(),
                args: args.iter().map(|w| word(w)).collect(),
            }),
            ["W", ref files @ ..] => parsed.writes.extend(files.iter().map(|w| word(w))),
            _ => return Err("cannot check this command".into()),
        }
    }
    Ok(parsed)
}

#[cfg(not(windows))]
pub fn parse(command: &str) -> Result<Parsed, String> {
    Ok(sh::parse(command))
}
