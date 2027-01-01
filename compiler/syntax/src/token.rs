//! 词法单元（spec/grammar.md 第 2 节）。

macro_rules! keywords {
    ($($v:ident = $s:literal),* $(,)?) => {
        /// 保留字。
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Kw { $($v),* }

        impl Kw {
            /// 全部关键字的写法。
            pub const ALL: &'static [&'static str] = &[$($s),*];

            pub fn from_str(s: &str) -> Option<Kw> {
                match s { $($s => Some(Kw::$v),)* _ => None }
            }

            pub fn as_str(self) -> &'static str {
                match self { $(Kw::$v => $s),* }
            }
        }
    };
}

keywords! {
    Act = "act", After = "after", And = "and", Apply = "apply", As = "as",
    Backward = "backward", Break = "break", Choice = "choice", Commutes = "commutes",
    Compensate = "compensate", Const = "const", Continue = "continue", Distinct = "distinct",
    Do = "do", Draft = "draft", During = "during", Else = "else", Expect = "expect",
    False = "false", Fire = "fire", Fn = "fn", For = "for", Forward = "forward", From = "from",
    Give = "give", Hold = "hold",
    If = "if", In = "in", Interface = "interface", Keep = "keep", Match = "match",
    Membrane = "membrane", Migrate = "migrate", Need = "need", Not = "not",
    Optional = "optional", Or = "or", Otherwise = "otherwise", Pay = "pay",
    Provide = "provide", Pub = "pub", Record = "record", Require = "require",
    Return = "return", Reweave = "reweave", SelfKw = "self", Set = "set", Strand = "strand",
    Test = "test", Together = "together", Tool = "tool", Trial = "trial", True = "true",
    Undo = "undo", Unweave = "unweave",
    Use = "use", Uses = "uses", Var = "var", View = "view", Wait = "wait", Weave = "weave",
    While = "while", Within = "within",
}

/// 符号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum P {
    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Dot,
    FatArrow,
    Arrow,
    Eq,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    RevAssign,
    Question,
    Pipe,
    DotDot,
    DotDotEq,
    At,
    Amp,
    Caret,
    Tilde,
    Shl,
    Shr,
}

impl P {
    pub fn as_str(self) -> &'static str {
        match self {
            P::LBrace => "{",
            P::RBrace => "}",
            P::LParen => "(",
            P::RParen => ")",
            P::LBracket => "[",
            P::RBracket => "]",
            P::Comma => ",",
            P::Colon => ":",
            P::Dot => ".",
            P::FatArrow => "=>",
            P::Arrow => "->",
            P::Eq => "=",
            P::EqEq => "==",
            P::NotEq => "!=",
            P::Lt => "<",
            P::Le => "<=",
            P::Gt => ">",
            P::Ge => ">=",
            P::Plus => "+",
            P::Minus => "-",
            P::Star => "*",
            P::Slash => "/",
            P::Percent => "%",
            P::RevAssign => "<~",
            P::Question => "?",
            P::Pipe => "|",
            P::DotDot => "..",
            P::DotDotEq => "..=",
            P::At => "@",
            P::Amp => "&",
            P::Caret => "^",
            P::Tilde => "~",
            P::Shl => "<<",
            P::Shr => ">>",
        }
    }
}

/// 字符串里的一段：原样文字，或插值表达式的源码。
#[derive(Debug, Clone, PartialEq)]
pub enum StrPart {
    Lit(String),
    Interp { src: String, line: u32, col: u32 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Kw(Kw),
    /// 整数的原文（含 `0x` / `0b` 前缀，已去掉下划线）。
    Int(String),
    /// 浮点数的原文（已去掉下划线）。
    Float(String),
    /// 带单位的量，例如 `100ms`。
    Qty { num: String, unit: String },
    Str(Vec<StrPart>),
    Char(char),
    /// 多行字符串（各行以 `\\` 开头）。
    MStr(String),
    /// 一行文档注释的文字。
    Doc(String),
    P(P),
    NL,
    Eof,
}

impl Tok {
    /// 诊断里用来描述"遇到了什么"。
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("name `{s}`"),
            Tok::Kw(k) => format!("keyword `{}`", k.as_str()),
            Tok::Int(s) | Tok::Float(s) => format!("number `{s}`"),
            Tok::Qty { num, unit } => format!("quantity `{num}{unit}`"),
            Tok::Str(_) => "a string".into(),
            Tok::Char(_) => "a character".into(),
            Tok::MStr(_) => "a multi-line string".into(),
            Tok::Doc(_) => "a doc comment".into(),
            Tok::P(p) => format!("`{}`", p.as_str()),
            Tok::NL => "the end of the line".into(),
            Tok::Eof => "the end of the file".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
    pub col: u32,
    /// 是不是这一物理行的第一个词法单元。
    pub first_on_line: bool,
    /// 所在行的缩进（空格数），只在 `first_on_line` 时有意义。
    pub indent: u32,
    /// 多行字符串后续各行的 (行号, 缩进)。
    pub cont_lines: Vec<(u32, u32)>,
    /// 原文在源码里的范围（按字符数，不含 `end`）。格式化器用它取数字、字符串的原样写法；
    /// `NL` 和 `Eof` 没有意义。
    pub start: usize,
    pub end: usize,
}

/// 一条普通注释（`//`）。语法分析不看它，格式化器要把它放回原处。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub line: u32,
    pub col: u32,
    /// 是不是独占一行（前面只有空格）。
    pub own_line: bool,
    /// 从 `//` 到行尾的原文，不含行尾空白。
    pub text: String,
}
