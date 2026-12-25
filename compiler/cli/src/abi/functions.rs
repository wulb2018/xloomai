//! 格式 2 的 C 函数。先解析出唯一的原型，再供三种输出共用。
use super::{objects, present, validate_names, Record, Target};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Function {
    pub name: String,
    #[serde(default, deserialize_with = "present")]
    x_name: Option<String>,
    abi: String,
    returns: String,
    #[serde(deserialize_with = "objects")]
    params: Vec<Param>,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Value,
    Bytes,
    BytesOrNull,
    Length,
    Out,
    Callback,
    Context,
}

// JSON 枚举默认也接受 {"out": null}。声明中的 mode 只能写字符串。
fn mode_name<'de, D: Deserializer<'de>>(d: D) -> Result<Mode, D::Error> {
    let name = String::deserialize(d)?;
    Mode::deserialize(serde::de::value::StringDeserializer::<D::Error>::new(name))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Param {
    name: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    x_name: Option<String>,
    #[serde(deserialize_with = "mode_name")]
    mode: Mode,
    #[serde(rename = "type")]
    ty: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    length: Option<String>,
}

impl Param {
    fn x_name(&self) -> &str {
        self.x_name.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Serialize)]
pub(super) struct Prototype<'a> {
    pub name: &'a str,
    x_name: &'a str,
    abi: &'a str,
    returns: &'a str,
    params: &'a [Param],
    pub c_type: String,
    #[serde(skip)]
    pub declaration: String,
    pub x_signature: Option<String>,
    success_code: Option<i32>,
}

impl Function {
    pub fn x_name(&self) -> &str {
        self.x_name.as_deref().unwrap_or(&self.name)
    }

    pub fn resolve<'a>(
        &'a self,
        target: Target,
        records: &HashMap<&str, &Record>,
    ) -> Result<Prototype<'a>, String> {
        let name = &self.name;
        if self.abi != "c" {
            return Err(format!("{name}: 仅支持目标默认的 C 调用约定 c"));
        }
        if target.scalar(name).is_some() {
            return Err(format!("{name}: 函数与 C 标量重名"));
        }
        validate_names(
            self.params.iter().map(|p| (p.name.as_str(), p.x_name())),
            name,
        )?;
        let value = |ty: &str| {
            target
                .scalar(ty)
                .map(|(_, x)| x)
                .or_else(|| records.get(ty).map(|r| r.x_name()))
                .ok_or_else(|| format!("{name}: 未声明或不支持的按值类型 {ty:?}"))
        };
        let ret = if self.returns == "void" {
            "Unit"
        } else {
            value(&self.returns)?
        };
        let mut c = Vec::new();
        let mut x = Vec::new();
        let mut output = None;
        let mut callback = false;
        for (index, p) in self.params.iter().enumerate() {
            let err = |why: &str| format!("{name}.{}: {why}", p.name);
            let next = self.params.get(index + 1);
            let prev = index.checked_sub(1).map(|i| self.params[i].mode);
            let ty = p.ty.as_str();
            let xn = p.x_name();
            if p.length.is_some() && !matches!(p.mode, Mode::Bytes | Mode::BytesOrNull) {
                return Err(err("仅字节输入能指定 length"));
            }
            match p.mode {
                Mode::Value => {
                    x.push(format!("{xn}: {}", value(ty)?));
                    c.push(ty.to_owned());
                }
                Mode::Bytes | Mode::BytesOrNull => {
                    if ty != "uint8_t"
                        || !next.is_some_and(|n| {
                            n.mode == Mode::Length && p.length.as_ref() == Some(&n.name)
                        })
                    {
                        return Err(err(
                            "字节输入的类型须为 uint8_t，length 须指向紧随其后的长度参数",
                        ));
                    }
                    c.push("const uint8_t *".into());
                    x.push(format!("{xn}: Bytes"));
                }
                Mode::Length => {
                    if ty != "size_t" || !matches!(prev, Some(Mode::Bytes | Mode::BytesOrNull)) {
                        return Err(err("长度参数须为紧随字节输入的 size_t"));
                    }
                    c.push("size_t".into());
                }
                Mode::Out => {
                    if output.is_some() || self.returns != "int" {
                        return Err(err("只支持一个输出参数和 int 状态码，零为成功"));
                    }
                    output = Some(value(ty)?);
                    c.push(format!("{ty} *"));
                }
                Mode::Callback => {
                    if ty != "byte_callback"
                        || callback
                        || !next.is_some_and(|n| n.mode == Mode::Context)
                    {
                        return Err(err("只支持一对同步 byte_callback 和 context"));
                    }
                    callback = true;
                    c.push("uint32_t (*)(void *, uint8_t)".into());
                }
                Mode::Context => {
                    if ty != "void" || prev != Some(Mode::Callback) {
                        return Err(err("context 必须紧随回调，类型写 void"));
                    }
                    c.push("void *".into());
                }
            }
        }
        let params = if c.is_empty() {
            "void".into()
        } else {
            c.join(", ")
        };
        let result = output.map_or_else(|| ret.to_string(), |t| format!("Result[{t}, I32]"));
        Ok(Prototype {
            name,
            x_name: self.x_name(),
            abi: &self.abi,
            returns: &self.returns,
            params: &self.params,
            c_type: format!("{} (*)({params})", self.returns),
            declaration: format!("{} {name}({params})", self.returns),
            x_signature: (!callback).then(|| {
                format!(
                    "fn {}({}) -> {result} uses fire",
                    self.x_name(),
                    x.join(", ")
                )
            }),
            success_code: output.map(|_| 0),
        })
    }
}
