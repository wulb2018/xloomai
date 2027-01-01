//! 标准输入输出上的 JSON-RPC：每条消息前面是 `Content-Length: 字节数`。

use std::io::{self, BufRead, Write};

use serde_json::{json, Value};

/// 单条消息的上限：再大的一定是出错了，不去分配内存。
const MAX: usize = 256 << 20;

/// 读一条消息；输入结束时返回 `None`。
pub fn read(r: &mut impl BufRead) -> io::Result<Option<Value>> {
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    let mut len: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().ok();
            }
        }
    }
    let n = len.filter(|n| *n <= MAX).ok_or_else(|| bad("the message header has no valid Content-Length"))?;
    let mut body = vec![0; n];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(|e| bad(&format!("the message is not valid JSON: {e}")))
}

fn send(v: &Value) {
    let body = v.to_string();
    let mut out = io::stdout().lock();
    // 编辑器已经退出时写不出去；读到输入结束就会退出，这里不用处理。
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
    let _ = out.flush();
}

pub fn reply(id: &Value, result: Value) {
    send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

pub fn fail(id: &Value, code: i32, message: &str) {
    send(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
}

pub fn notify(method: &str, params: Value) {
    send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_framed_messages() {
        let raw = b"Content-Length: 7\r\nContent-Type: x\r\n\r\n{\"a\":1}content-length: 2\r\n\r\n{}";
        let mut r = &raw[..];
        assert_eq!(super::read(&mut r).unwrap().unwrap()["a"], 1);
        assert_eq!(super::read(&mut r).unwrap().unwrap(), serde_json::json!({}));
        assert!(super::read(&mut r).unwrap().is_none());
        assert!(super::read(&mut &b"Hello: 1\r\n\r\n"[..]).is_err());
    }
}
