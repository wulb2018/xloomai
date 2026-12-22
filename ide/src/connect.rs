//! 外面的工具（MCP 服务）的设置：`xloom/mcp.json`，格式和 Claude Code 的 `.mcp.json` 一样。
//!
//! 多一种写法：`${key}` 换成用户存在凭据管理器里的 key，每个服务一个，名字是 `mcp-服务名`。
//! key 只交给存它时写的地址；启动程序的服务，地址写 `localhost`。

use std::{fs, path::PathBuf};

use serde_json::{json, Map, Value};
use x_mcp::Config;

use crate::settings::{address, group, home};

const KEY: &str = "${key}";

pub fn file() -> PathBuf {
    home().join("mcp.json")
}

/// 所有服务的设置，原样。
fn load() -> Result<Map<String, Value>, String> {
    let path = file();
    let wrong = |e: String| format!("{} 有误：{e}", path.display());
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(wrong(e.to_string())),
    };
    let all: Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| wrong(e.to_string()))?;
    match all.get("mcpServers") {
        Some(Value::Object(servers)) => Ok(servers.clone()),
        _ => Err(wrong("没有 mcpServers 这一项".into())),
    }
}

fn save(servers: Map<String, Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!({ "mcpServers": servers })).expect("都能写成 JSON");
    fs::create_dir_all(home())
        .and_then(|()| fs::write(file(), text))
        .map_err(|e| format!("写不了 {}：{e}", file().display()))
}

/// 没有设置文件时建一个空的，用户才有地方改。
pub fn prepare() -> Result<(), String> {
    if file().exists() { Ok(()) } else { save(Map::new()) }
}

pub fn names() -> Vec<String> {
    load().map(|all| all.keys().cloned().collect()).unwrap_or_default()
}

/// 一个服务是什么：启动哪个程序，或者连哪个网址。只给人看，不带 key 和请求头。
pub fn about(server: &Value) -> String {
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), String::from);
    match (server.get("command"), server.get("url")) {
        (Some(command), _) => {
            let args = server.get("args").and_then(Value::as_array).into_iter().flatten();
            args.fold(text(command), |line, a| format!("{line} {}", text(a)))
        }
        (_, Some(url)) => text(url),
        _ => "写得不完整".into(),
    }
}

/// 一行一个。
pub fn show() -> Result<String, String> {
    Ok(load()?.iter().map(|(name, s)| format!("{name}　{}\n", about(s))).collect())
}

pub fn add(name: &str, server: Value) -> Result<(), String> {
    let good = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    if name.is_empty() || name.len() > 40 || !name.chars().all(good) {
        return Err("名字用字母、数字、`-`、`_`，不超过 40 个".into());
    }
    let mut all = load()?;
    if all.contains_key(name) {
        return Err(format!("已经接了一个叫 {name} 的，要换就先 remove"));
    }
    all.insert(name.into(), server);
    save(all)
}

pub fn remove(name: &str) -> Result<(), String> {
    let mut all = load()?;
    all.remove(name).ok_or_else(|| format!("没有接叫 {name} 的"))?;
    save(all)
}

/// 它的 key 叫什么、发给哪里。用不到 key 的返回 `None`。
pub fn key(name: &str) -> Result<Option<(String, String)>, String> {
    let server = one(name)?;
    if !server.to_string().contains(KEY) {
        return Ok(None);
    }
    let to = match server.get("url").and_then(Value::as_str) {
        Some(url) => address(url)?.0,
        None => "localhost".into(),
    };
    Ok(Some((format!("mcp-{name}"), to)))
}

fn one(name: &str) -> Result<Value, String> {
    load()?.remove(name).ok_or_else(|| {
        let all = names();
        let all = if all.is_empty() { "一个都没有".into() } else { all.join("、") };
        format!("没有接叫 {name} 的。接着的有：{all}")
    })
}

/// 能直接用的设置，key 已经填进去。
pub fn config(name: &str) -> Result<Config, String> {
    let mut server = one(name)?;
    if let Some((key, to)) = key(name)? {
        let to = x_keys::check(&key, &to)?;
        let secret = match x_keys::Keys::open(&group())?.get(&key)? {
            Some((secret, bound)) if bound == to => secret,
            Some((_, bound)) => return Err(format!("名叫 {key} 的 key 只能发给 {bound}，不是 {to}")),
            None => return Err(format!("它要用的 key 还没有存，名字是 {key}")),
        };
        fill(&mut server, secret.expose());
    }
    let text = json!({ "mcpServers": { name: server } }).to_string();
    x_mcp::read(&text)?.pop().ok_or_else(|| "设置是空的".into())
}

fn fill(value: &mut Value, key: &str) {
    match value {
        Value::String(s) => *s = s.replace(KEY, key),
        Value::Array(all) => all.iter_mut().for_each(|v| fill(v, key)),
        Value::Object(all) => all.values_mut().for_each(|v| fill(v, key)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_everywhere_but_the_description() {
        let mut s = json!({"command": "npx", "args": ["-y", "a", 1], "env": {"TOKEN": "x ${key}"}});
        assert_eq!(about(&s), "npx -y a 1");
        fill(&mut s, "k\"1");
        assert_eq!(s["env"]["TOKEN"], "x k\"1");
        assert_eq!(about(&json!({"url": "https://a.com/mcp", "headers": {"A": "b"}})), "https://a.com/mcp");
    }
}
