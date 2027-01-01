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
        f.write_str("a JSON value")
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
                return Err(A::Error::custom(format!("duplicate field {k}")));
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
            let bound = limit
                .as_u64()
                .ok_or("invalid length limit in the description")? as usize;
            if (key == lo && n < bound) || (key == hi && n > bound) {
                return Err(format!("length {n} does not satisfy {key} {bound}"));
            }
        }
    }
    Ok(())
}
pub fn validate(s: &Value, v: &Value) -> Result<(), String> {
    check(s, s, v, 0)
}
fn check(root: &Value, s: &Value, v: &Value, depth: usize) -> Result<(), String> {
    if depth > 192 {
        return Err("the schema references or the input are nested too deeply".into());
    }
    if let Some(r) = s.get("$ref") {
        let name = r
            .as_str()
            .and_then(|r| r.strip_prefix("#/$defs/"))
            .ok_or("unsupported schema reference")?;
        return check(
            root,
            root["$defs"].get(name).ok_or("missing type definition")?,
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
        return Err(format!("no case matches ({})", reasons.join(", ")));
    }
    if let Some(c) = s.get("const") {
        return if c == v {
            Ok(())
        } else {
            Err(format!("expected {c}"))
        };
    }
    if s["enum"].as_array().is_some_and(|a| !a.contains(v)) {
        return Err("there is no such enum value".into());
    }
    let ty = s["type"].as_str().ok_or("the schema has no type")?;
    match ty {
        "null" if v.is_null() => {}
        "boolean" if v.is_boolean() => {}
        "number" | "integer" if v.is_number() => {
            if ty == "integer" && integer(v).is_none() {
                return Err("expected an exact 64-bit integer".into());
            }
            for key in ["minimum", "maximum", "exclusiveMaximum"] {
                if let Some(bound) = s.get(key) {
                    let ord = if let (Some(a), Some(b)) = (integer(v), integer(bound)) {
                        a.cmp(&b)
                    } else {
                        v.as_f64()
                            .unwrap()
                            .partial_cmp(&bound.as_f64().ok_or("invalid number limit")?)
                            .ok_or("invalid number")?
                    };
                    if match key {
                        "minimum" => ord.is_lt(),
                        "maximum" => ord.is_gt(),
                        _ => !ord.is_lt(),
                    } {
                        return Err(format!("{v} does not satisfy {key} {bound}"));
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
                return Err("invalid duration format or overflow".into());
            }
            if s["contentEncoding"] == "base64" {
                let len = STANDARD.decode(text).map_err(|_| "invalid Base64")?.len();
                count(s, len, "x-minBytes", "x-maxBytes")?
            }
        }
        "array" if v.is_array() => {
            let a = v.as_array().unwrap();
            count(s, a.len(), "minItems", "maxItems")?;
            if let Some(prefix) = s.get("prefixItems") {
                let pair = prefix
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or("the schema of a map entry must have a key and a value")?;
                if a.len() != 2 {
                    return Err("a map entry needs a pair of key and value".into());
                }
                for (i, (item, x)) in pair.iter().zip(a).enumerate() {
                    check(root, item, x, depth + 1).map_err(|e| format!("[{i}] {e}"))?
                }
            } else if let Some(item) = s.get("items") {
                for (i, x) in a.iter().enumerate() {
                    check(root, item, x, depth + 1).map_err(|e| format!("[{i}] {e}"))?
                }
            }
        }
        "object" if v.is_object() => {
            let o = v.as_object().unwrap();
            if let Some(required) = s["required"].as_array() {
                for key in required {
                    let k = key.as_str().ok_or("invalid item in `required`")?;
                    if !o.contains_key(k) {
                        return Err(format!("missing field {k}"));
                    }
                }
            }
            for (k, x) in o {
                let field = s["properties"].get(k).unwrap_or(&s["additionalProperties"]);
                if field == false {
                    return Err(format!("unknown field {k}"));
                }
                check(root, field, x, depth + 1).map_err(|e| format!("{k} {e}"))?
            }
        }
        _ => return Err(format!("expected {ty}")),
    }
    Ok(())
}
