//! 工具的清单，以及工具给出的结果。

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;

use crate::{web, Content, Tool};

pub struct Entry {
    pub tool: Tool,
    /// 新版协议里，有些参数要同时写进请求头：请求头的名字，参数在哪里。
    marks: Vec<(String, Vec<String>)>,
}

impl Entry {
    /// 没有名字、或者请求头标得不对的工具不能用，返回 `None`。
    pub fn read(v: &Value) -> Option<Self> {
        let schema = v
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({"type": "object"}));
        let mut marks = Vec::new();
        find(&schema, &mut Vec::new(), &mut marks)?;
        for (i, (name, _)) in marks.iter().enumerate() {
            if marks[..i]
                .iter()
                .any(|(other, _)| other.eq_ignore_ascii_case(name))
            {
                return None;
            }
        }
        Some(Self {
            tool: Tool {
                name: v.get("name")?.as_str()?.into(),
                description: v
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                input_schema: schema,
            },
            marks,
        })
    }

    pub fn headers(&self, args: &Value) -> Vec<(String, String)> {
        self.marks
            .iter()
            .filter_map(|(name, path)| {
                let text = match path.iter().try_fold(args, |v, key| v.get(key))? {
                    Value::Null => return None,
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                Some((format!("Mcp-Param-{name}"), web::header_value(&text)))
            })
            .collect()
    }
}

/// 只有一层层 `properties` 里的文字、整数、真假可以标 `x-mcp-header`。标在别处的整个工具都不能用。
fn find(
    schema: &Value,
    path: &mut Vec<String>,
    out: &mut Vec<(String, Vec<String>)>,
) -> Option<()> {
    let Some(map) = schema.as_object() else {
        return Some(());
    };
    if let Some(mark) = map.get("x-mcp-header") {
        let name = mark.as_str().filter(|n| web::is_token(n))?;
        let kind = map.get("type").and_then(Value::as_str)?;
        if path.is_empty() || !["string", "integer", "boolean"].contains(&kind) {
            return None;
        }
        out.push((name.into(), path.clone()));
    }
    for (key, v) in map {
        if key == "properties" {
            for (name, v) in v.as_object()? {
                path.push(name.clone());
                find(v, path, out)?;
                path.pop();
            }
        } else if !["default", "const", "enum", "examples"].contains(&key.as_str()) && marked(v) {
            return None;
        }
    }
    Some(())
}

fn marked(v: &Value) -> bool {
    match v {
        Value::Object(map) => map.contains_key("x-mcp-header") || map.values().any(marked),
        Value::Array(list) => list.iter().any(marked),
        _ => false,
    }
}

/// 工具的结果。工具自己说失败时，把它说的原因作为错误。
pub fn result(v: &Value) -> Result<Vec<Content>, String> {
    if v["resultType"] == "input_required" {
        return Err(
            "this tool must ask the user some questions first, which is not supported yet".into(),
        );
    }
    let mut out: Vec<_> = v["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(content)
        .collect();
    if out.is_empty() {
        match v.get("structuredContent") {
            Some(data) if !data.is_null() => out.push(Content::Text(data.to_string())),
            _ => {}
        }
    }
    if v["isError"] != true {
        return Ok(out);
    }
    let why: Vec<_> = out
        .iter()
        .filter_map(|c| match c {
            Content::Text(text) if !text.trim().is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect();
    Err(if why.is_empty() {
        "the tool failed but gave no reason".into()
    } else {
        why.join("\n")
    })
}

fn content(v: &Value) -> Content {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let size = |data: &str| match data.len() / 4 * 3 {
        n if n < 1024 => format!("{n} bytes"),
        n => format!("{} KB", n / 1024),
    };
    Content::Text(match v["type"].as_str().unwrap_or("") {
        "text" => text(v, "text"),
        "image" => match STANDARD.decode(text(v, "data")) {
            Ok(bytes) => return Content::Picture(bytes),
            Err(_) => "(an image, but its data is damaged)".into(),
        },
        "audio" => format!(
            "(audio, {}, {}; cannot be played)",
            text(v, "mimeType"),
            size(&text(v, "data"))
        ),
        "resource_link" => {
            let (name, about) = (text(v, "name"), text(v, "description"));
            let about = if about.is_empty() {
                about
            } else {
                format!(", {about}")
            };
            format!("(a link: {name}{about}, {})", text(v, "uri"))
        }
        "resource" => {
            let inside = &v["resource"];
            let uri = text(inside, "uri");
            match inside.get("text").and_then(Value::as_str) {
                Some(words) => format!("{uri}:\n{words}"),
                None => format!(
                    "(a file: {uri}, {}, {}; cannot be shown)",
                    text(inside, "mimeType"),
                    size(&text(inside, "blob"))
                ),
            }
        }
        other => format!("(content of unknown type {other})"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_kind_of_content() {
        let text = |s: &str| Content::Text(s.into());
        let got = result(&json!({"content": [
            {"type": "text", "text": "你好"},
            {"type": "image", "data": "AQID", "mimeType": "image/png"},
            {"type": "image", "data": "?"},
            {"type": "audio", "data": "AAAA", "mimeType": "audio/wav"},
            {"type": "resource_link", "uri": "file:///a.txt", "name": "a.txt", "description": "说明"},
            {"type": "resource", "resource": {"uri": "file:///b.txt", "text": "内容"}},
            {"type": "resource", "resource": {"uri": "file:///c.bin", "blob": "AAAA", "mimeType": "x/y"}},
            {"type": "new"}
        ]}))
        .unwrap();
        assert_eq!(
            got,
            [
                text("你好"),
                Content::Picture(vec![1, 2, 3]),
                text("(an image, but its data is damaged)"),
                text("(audio, audio/wav, 3 bytes; cannot be played)"),
                text("(a link: a.txt, 说明, file:///a.txt)"),
                text("file:///b.txt:\n内容"),
                text("(a file: file:///c.bin, x/y, 3 bytes; cannot be shown)"),
                text("(content of unknown type new)"),
            ]
        );
        assert_eq!(
            result(&json!({"content": [], "structuredContent": {"a": 1}})),
            Ok(vec![text("{\"a\":1}")])
        );
        assert_eq!(result(&json!({"content": []})), Ok(vec![]));
        let failed =
            json!({"isError": true, "content": [{"type": "text", "text": "没有这个文件"}]});
        assert_eq!(result(&failed), Err("没有这个文件".into()));
        assert!(result(&json!({"isError": true}))
            .unwrap_err()
            .contains("gave no reason"));
        assert!(result(&json!({"resultType": "input_required"}))
            .unwrap_err()
            .contains("not supported yet"));
    }

    #[test]
    fn marked_parameters_go_into_headers() {
        let entry = |schema: Value| Entry::read(&json!({"name": "t", "inputSchema": schema}));
        let good = entry(json!({"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
            "deep": {"type": "object", "properties": {"n": {"type": "integer", "x-mcp-header": "N"}}},
            "yes": {"type": "boolean", "x-mcp-header": "Yes"},
            "x-mcp-header": {"type": "string"}
        }}))
        .unwrap();
        let mut got =
            good.headers(&json!({"region": "Hello, 世界", "deep": {"n": -7}, "yes": null}));
        got.sort();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            got,
            [
                pair("Mcp-Param-N", "-7"),
                pair("Mcp-Param-Region", "=?base64?SGVsbG8sIOS4lueVjA==?=")
            ]
        );
        let one = |v: Value| json!({"type": "object", "properties": {"a": v}});
        for bad in [
            one(json!({"type": "string", "x-mcp-header": ""})),
            one(json!({"type": "string", "x-mcp-header": "a b"})),
            one(json!({"type": "number", "x-mcp-header": "A"})),
            one(json!({"type": "array", "items": {"type": "string", "x-mcp-header": "A"}})),
            json!({"properties": {"a": {"type": "string", "x-mcp-header": "A"}, "b": {"type": "string", "x-mcp-header": "a"}}}),
        ] {
            assert!(entry(bad.clone()).is_none(), "{bad}");
        }
    }
}
