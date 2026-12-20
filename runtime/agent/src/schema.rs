//! 只处理 spec/agent.md 约定的 Schema 子集，引用仅能指向同一份说明。
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

struct Unique(Value);
struct Json;
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Json)
    }
}
impl<'de> Visitor<'de> for Json {
    type Value = Unique;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON 值")
    }
    fn visit_unit<E>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
    fn visit_bool<E>(self, v: bool) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_str<E>(self, v: &str) -> Result<Unique, E> {
        Ok(Unique(v.into()))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
        let mut arr = vec![];
        while let Some(Unique(v)) = seq.next_element()? {
            arr.push(v)
        }
        Ok(Unique(arr.into()))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Unique, A::Error> {
        let mut obj = Map::new();
        while let Some((k, Unique(v))) = map.next_entry::<String, Unique>()? {
            if obj.contains_key(&k) {
                return Err(A::Error::custom(format!("重复字段 {k}")));
            }
            obj.insert(k, v);
        }
        Ok(Unique(Value::Object(obj)))
    }
}
pub fn parse(text: &str) -> Result<Value, String> {
    serde_json::from_str::<Unique>(text)
        .map(|x| x.0)
        .map_err(|e| e.to_string())
}

pub fn integer(v: &Value) -> Option<i128> {
    v.as_i64()
        .map(i128::from)
        .or_else(|| v.as_u64().map(i128::from))
}
const UNITS: [(&str, i64); 6] = [
    ("h", 3600000000000),
    ("min", 60000000000),
    ("s", 1000000000),
    ("ms", 1000000),
    ("us", 1000),
    ("ns", 1),
];
pub fn nanos(s: &str) -> Option<i64> {
    let i = s.find(|c: char| !c.is_ascii_digit())?;
    let n = s[..i].parse::<i64>().ok()?;
    n.checked_mul(UNITS.iter().find(|(u, _)| *u == &s[i..])?.1)
}
pub fn duration(n: i64) -> String {
    let (unit, scale) = UNITS.iter().find(|(_, s)| n % s == 0).unwrap();
    format!("{}{unit}", n / scale)
}
fn count(s: &Value, n: usize, lo: &str, hi: &str) -> Result<(), String> {
    for key in [lo, hi] {
        if let Some(limit) = s.get(key) {
            let bound = limit.as_u64().ok_or("说明中的长度限制无效")? as usize;
            if (key == lo && n < bound) || (key == hi && n > bound) {
                return Err(format!("长度 {n} 不满足 {key} {bound}"));
            }
        }
    }
    Ok(())
}
fn bytes_len(s: &Value, n: usize) -> Result<(), String> {
    let Some(desc) = s["description"]
        .as_str()
        .and_then(|d| d.strip_suffix(" 字节）"))
        .and_then(|d| d.rsplit_once("（长度 "))
    else {
        return Ok(());
    };
    let Some((lo, hi)) = desc.1.split_once("..") else {
        return Ok(());
    };
    let parse = |x: &str| -> Result<usize, String> {
        let t = x.replace('_', "");
        let (radix, body) = ["0x", "0o", "0b"]
            .into_iter()
            .zip([16, 8, 2])
            .find_map(|(p, r)| t.strip_prefix(p).map(|v| (r, v)))
            .unwrap_or((10, &t));
        usize::from_str_radix(body, radix).map_err(|_| "字节长度限制无效".into())
    };
    let end = parse(hi.trim_start_matches('='))?;
    if n < parse(lo)? || n > end || (n == end && !hi.starts_with('=')) {
        return Err(format!("字节长度 {n} 不满足 {}", desc.1));
    }
    Ok(())
}
pub fn validate(s: &Value, v: &Value) -> Result<(), String> {
    check(s, s, v, 0)
}
fn check(root: &Value, s: &Value, v: &Value, depth: usize) -> Result<(), String> {
    if depth > 192 {
        return Err("Schema 引用或输入嵌套过深".into());
    }
    if let Some(r) = s.get("$ref") {
        let name = r
            .as_str()
            .and_then(|r| r.strip_prefix("#/$defs/"))
            .ok_or("不支持的 Schema 引用")?;
        return check(
            root,
            root["$defs"].get(name).ok_or("缺少类型定义")?,
            v,
            depth + 1,
        );
    }
    if let Some(options) = s["anyOf"].as_array() {
        let mut reasons = Vec::new();
        for option in options {
            match check(root, option, v, depth + 1) {
                Ok(()) => return Ok(()),
                Err(e) => reasons.push(e),
            }
        }
        return Err(format!("不满足任何分支（{}）", reasons.join("，")));
    }
    if let Some(c) = s.get("const") {
        return if c == v {
            Ok(())
        } else {
            Err(format!("需要 {c}"))
        };
    }
    if s["enum"].as_array().is_some_and(|a| !a.contains(v)) {
        return Err("无此枚举值".into());
    }
    let ty = s["type"].as_str().ok_or("Schema 缺少类型")?;
    match ty {
        "null" if v.is_null() => {}
        "boolean" if v.is_boolean() => {}
        "number" | "integer" if v.is_number() => {
            if ty == "integer" && integer(v).is_none() {
                return Err("需要精确的 64 位整数".into());
            }
            for key in ["minimum", "maximum", "exclusiveMaximum"] {
                if let Some(bound) = s.get(key) {
                    let ord = if let (Some(a), Some(b)) = (integer(v), integer(bound)) {
                        a.cmp(&b)
                    } else {
                        v.as_f64()
                            .unwrap()
                            .partial_cmp(&bound.as_f64().ok_or("数值限制无效")?)
                            .ok_or("无效数值")?
                    };
                    if match key {
                        "minimum" => ord.is_lt(),
                        "maximum" => ord.is_gt(),
                        _ => !ord.is_lt(),
                    } {
                        return Err(format!("{v} 不满足 {key} {bound}"));
                    }
                }
            }
        }
        "string" if v.is_string() => {
            let text = v.as_str().unwrap();
            count(s, text.chars().count(), "minLength", "maxLength")?;
            if s.get("pattern").is_some()
                && (s["pattern"] != "^[0-9]+(ns|us|ms|s|min|h)$" || nanos(text).is_none())
            {
                return Err("时长格式错误或溢出".into());
            }
            if s["contentEncoding"] == "base64" {
                bytes_len(s, STANDARD.decode(text).map_err(|_| "Base64 无效")?.len())?
            }
        }
        "array" if v.is_array() => {
            let a = v.as_array().unwrap();
            count(s, a.len(), "minItems", "maxItems")?;
            if let Some(item) = s.get("items") {
                for (i, x) in a.iter().enumerate() {
                    check(root, item, x, depth + 1).map_err(|e| format!("[{i}] {e}"))?
                }
            }
        }
        "object" if v.is_object() => {
            let o = v.as_object().unwrap();
            if let Some(required) = s["required"].as_array() {
                for key in required {
                    let k = key.as_str().ok_or("required 项无效")?;
                    if !o.contains_key(k) {
                        return Err(format!("缺少字段 {k}"));
                    }
                }
            }
            for (k, x) in o {
                let field = s["properties"].get(k).unwrap_or(&s["additionalProperties"]);
                if field == false {
                    return Err(format!("多余字段 {k}"));
                }
                check(root, field, x, depth + 1).map_err(|e| format!("{k} {e}"))?
            }
        }
        _ => return Err(format!("需要 {ty}")),
    }
    Ok(())
}
