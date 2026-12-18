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

impl Diag {
    pub fn new(code: &'static str, line: u32, col: u32, message: impl Into<String>) -> Self {
        Diag { code, line, col, message: message.into(), hint: None, fix: None }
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
        let mut s = format!("{file}:{}:{}: 错误 {}: {}", self.line, self.col, self.code, self.message);
        if let Some(h) = &self.hint {
            s.push_str("\n  提示: ");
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
            "{{\"file\":{},\"line\":{},\"col\":{},\"code\":\"{}\",\"message\":{},\"hint\":{},\"fix\":{}}}",
            json_str(file),
            self.line,
            self.col,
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
