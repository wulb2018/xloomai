//! 诊断：错误码、位置、说明、提示与可机械套用的改法（spec/diagnostics.md）。

/// 可以机械套用的改法：把第 `line` 行第 `col` 列起的 `len` 个字符替换成 `replace`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub replace: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub code: &'static str,
    pub line: u32,
    pub col: u32,
    pub message: String,
    pub hint: Option<String>,
    pub fix: Option<Fix>,
}

/// 属于警告的诊断码（spec/diagnostics.md 第 1 节）。警告不使检查失败，也不影响生成的代码。
pub const WARNINGS: &[&str] = &["X0312", "X0460", "X0482", "X0483"];

impl Diag {
    /// 这条诊断是不是警告。级别由诊断码决定。
    pub fn is_warning(&self) -> bool {
        WARNINGS.contains(&self.code)
    }

    /// `"error"` 或 `"warning"`（JSON 的 `severity` 字段）。
    pub fn severity(&self) -> &'static str {
        if self.is_warning() {
            "warning"
        } else {
            "error"
        }
    }

    pub fn new(code: &'static str, line: u32, col: u32, message: impl Into<String>) -> Self {
        Diag { code, line, col, message: message.into(), hint: None, fix: None }
    }

    /// 改法是猜的：换成一个长得像的名字。`x check --fix` 不套用这样的。
    pub fn is_guess(&self) -> bool {
        self.hint.as_ref().is_some_and(|h| h.starts_with("did you mean"))
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }

    /// 给人看的格式。
    pub fn render(&self, file: &str) -> String {
        let level = if self.is_warning() { "warning" } else { "error" };
        let mut s = format!("{file}:{}:{}: {level} {}: {}", self.line, self.col, self.code, self.message);
        if let Some(h) = &self.hint {
            s.push_str("\n  hint: ");
            s.push_str(h);
        }
        s
    }

    /// 给机器读的格式：一行 JSON。
    pub fn render_json(&self, file: &str) -> String {
        let opt = |o: &Option<String>| o.as_ref().map_or("null".to_string(), |s| json_str(s));
        let fix = match &self.fix {
            None => "null".to_string(),
            Some(f) => format!(
                "{{\"line\":{},\"col\":{},\"len\":{},\"replace\":{}}}",
                f.line,
                f.col,
                f.len,
                json_str(&f.replace)
            ),
        };
        format!(
            "{{\"file\":{},\"line\":{},\"col\":{},\"severity\":\"{}\",\"code\":\"{}\",\"message\":{},\"hint\":{},\"fix\":{}}}",
            json_str(file),
            self.line,
            self.col,
            self.severity(),
            self.code,
            json_str(&self.message),
            opt(&self.hint),
            fix
        )
    }
}

/// 把字符串写成 JSON 字符串字面量。
pub fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
