//! 读设置文件，格式和 Claude Code 的 `.mcp.json` 相同。

use serde_json::{Map, Value};

use crate::{web, Config, How};

/// 读 `{"mcpServers": {名字: {"command", "args", "env"} | {"type": "http", "url", "headers"}}}`。
///
/// 文字里的 `${名字}` 和 `${名字:-没有时用的值}` 换成环境变量，和 Claude Code 一样。
pub fn read(text: &str) -> Result<Vec<Config>, String> {
    read_with(text, &|name| std::env::var(name).ok())
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn read_with(text: &str, env: Env) -> Result<Vec<Config>, String> {
    let all: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
        format!(
            "MCP 的设置不是正确的 JSON，第 {} 行第 {} 列附近有错",
            e.line(),
            e.column()
        )
    })?;
    let servers = all
        .get("mcpServers")
        .and_then(Value::as_object)
        .ok_or("MCP 的设置里没有 mcpServers 这一项")?;
    servers
        .iter()
        .map(|(name, v)| {
            let how = one(v, env).map_err(|e| format!("MCP 服务“{name}”的设置不对：{e}"))?;
            Ok(Config {
                name: name.clone(),
                how,
            })
        })
        .collect()
}

fn one(v: &Value, env: Env) -> Result<How, String> {
    let v = v.as_object().ok_or("应该是一个对象")?;
    let kind = match v.get("type") {
        None if v.contains_key("command") => "stdio",
        None if v.contains_key("url") => "http",
        None => return Err("要写 command（启动一个程序），或者写 url（连一个网址）".into()),
        Some(kind) => kind.as_str().ok_or("type 应该是文字")?,
    };
    match kind {
        "stdio" => {
            let command = text(v, "command", env)?;
            let args = match v.get("args") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(list)) => list
                    .iter()
                    .map(|a| plain(a).ok_or("args 里应该都是文字".into()).and_then(|a| fill(&a, env)))
                    .collect::<Result<_, String>>()?,
                Some(_) => return Err("args 应该是一个列表".into()),
            };
            Ok(How::Stdio { command, args, env: pairs(v, "env", env)? })
        }
        "http" | "streamable-http" | "streamableHttp" => {
            let url = text(v, "url", env)?;
            let headers = pairs(v, "headers", env)?;
            web::check(&url, &headers)?;
            Ok(How::Http { url, headers })
        }
        "sse" => Err("sse 是旧的连接方式，已经不用了。看看它的说明里有没有 http 的网址，常见的是把结尾的 /sse 换成 /mcp".into()),
        other => Err(format!("不认识的 type：{other}，只能是 stdio 或 http")),
    }
}

fn text(v: &Map<String, Value>, key: &str, env: Env) -> Result<String, String> {
    match v.get(key).and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => fill(s, env),
        _ => Err(format!("缺少 {key}")),
    }
}

fn pairs(v: &Map<String, Value>, key: &str, env: Env) -> Result<Vec<(String, String)>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(k, v)| {
                let v = plain(v).ok_or_else(|| format!("{key} 里的 {k} 应该是文字"))?;
                Ok((k.clone(), fill(&v, env)?))
            })
            .collect(),
        Some(_) => Err(format!("{key} 应该是一个对象")),
    }
}

/// 抄来的设置里，数字和真假常常没有加引号。
fn plain(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(v.to_string()),
        _ => None,
    }
}

fn fill(text: &str, env: Env) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        let Some(len) = rest[at..].find('}') else {
            break;
        };
        out.push_str(&rest[..at]);
        let inside = &rest[at + 2..at + len];
        let (name, other) = match inside.split_once(":-") {
            Some((name, other)) => (name, Some(other)),
            None => (inside, None),
        };
        match (env(name), other) {
            (Some(value), _) => out.push_str(&value),
            (None, Some(other)) => out.push_str(other),
            (None, None) => return Err(format!("用到了环境变量 {name}，但是电脑上没有设置它")),
        }
        rest = &rest[at + len + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_read(text: &str) -> Result<Vec<Config>, String> {
        read_with(text, &|name| (name == "KEY").then(|| "k-123".to_string()))
    }

    #[test]
    fn copied_settings_work() {
        let got = try_read(
            "\u{feff}{\"mcpServers\": {
                \"a\": {\"command\": \"npx\", \"args\": [\"-y\", \"some-server\", 8080], \"env\": {\"TOKEN\": \"${KEY}\", \"N\": 1}},
                \"b\": {\"type\": \"http\", \"url\": \"https://mcp.example.com/mcp\", \"headers\": {\"Authorization\": \"Bearer ${KEY}\"}},
                \"c\": {\"url\": \"http://localhost:${PORT:-3000}/mcp\"},
                \"d\": {\"type\": \"stdio\", \"command\": \"python\"}
            }, \"else\": 1}",
        )
        .unwrap();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        let how: Vec<_> = got.into_iter().map(|c| (c.name, c.how)).collect();
        assert_eq!(how.len(), 4);
        assert!(how.contains(&(
            "a".into(),
            How::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "some-server".into(), "8080".into()],
                env: vec![pair("N", "1"), pair("TOKEN", "k-123")],
            }
        )));
        assert!(how.contains(&(
            "b".into(),
            How::Http {
                url: "https://mcp.example.com/mcp".into(),
                headers: vec![pair("Authorization", "Bearer k-123")],
            }
        )));
        assert!(how.contains(&(
            "c".into(),
            How::Http {
                url: "http://localhost:3000/mcp".into(),
                headers: vec![]
            }
        )));
        assert!(how.contains(&(
            "d".into(),
            How::Stdio {
                command: "python".into(),
                args: vec![],
                env: vec![]
            }
        )));
    }

    #[test]
    fn mistakes_are_explained() {
        for (text, part) in [
            ("{", "不是正确的 JSON"),
            ("{}", "没有 mcpServers"),
            (r#"{"mcpServers": {"a": {}}}"#, "“a”"),
            (
                r#"{"mcpServers": {"a": {"type": "stdio"}}}"#,
                "缺少 command",
            ),
            (
                r#"{"mcpServers": {"a": {"command": "x", "args": "y"}}}"#,
                "args 应该是一个列表",
            ),
            (
                r#"{"mcpServers": {"a": {"command": "${NOPE}"}}}"#,
                "环境变量 NOPE",
            ),
            (
                r#"{"mcpServers": {"a": {"type": "sse", "url": "https://a.com/sse"}}}"#,
                "旧的连接方式",
            ),
            (
                r#"{"mcpServers": {"a": {"type": "ftp", "url": "https://a.com"}}}"#,
                "不认识的 type",
            ),
            (
                r#"{"mcpServers": {"a": {"url": "http://example.com/mcp"}}}"#,
                "https://",
            ),
            (
                r#"{"mcpServers": {"a": {"url": "http://localhost.example.com/mcp"}}}"#,
                "https://",
            ),
            (
                r#"{"mcpServers": {"a": {"url": "https://u:p@a.com/mcp"}}}"#,
                "用户名",
            ),
            (
                r#"{"mcpServers": {"a": {"url": "https://a.com", "headers": {"X": "a\r\nB: c"}}}}"#,
                "换行",
            ),
            (
                r#"{"mcpServers": {"a": {"url": "https://a.com", "headers": {"Host": "b.com"}}}}"#,
                "Host",
            ),
        ] {
            let e = try_read(text).unwrap_err();
            assert!(e.contains(part), "{text}\n{e}");
        }
    }
}
