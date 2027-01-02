//! 只按镜像内 XIR 类型表计算布局，外部 Schema 不参与指针或大小计算。
use crate::{program::Exit, schema};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use x_runtime::guard;
use x_xir::{
    xtype::{self, Layout, Layouts, XType},
    FieldLayout, TypeKind,
};

pub struct Signature {
    pub(crate) fields: Vec<FieldLayout>,
    size: usize,
    pub result: XType,
    pub result_size: usize,
}
impl Signature {
    pub fn parse(sig: &str, layouts: &mut Layouts<'_>) -> Result<Self, String> {
        let (params, ret) = sig
            .strip_prefix('(')
            .and_then(|s| s.split_once(") -> "))
            .ok_or("invalid tool signature")?;
        let mut fields = vec![];
        let mut sizes = vec![];
        let mut depth = 0usize;
        let mut start = 0;
        // 泛型实参里的逗号不是参数分隔符。
        for (i, c) in params
            .char_indices()
            .chain(std::iter::once((params.len(), ',')))
        {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth = depth
                        .checked_sub(1)
                        .ok_or("unbalanced brackets in the signature")?
                }
                ',' if depth == 0 && !params.is_empty() => {
                    let (name, ty) = params[start..i]
                        .trim()
                        .split_once(": ")
                        .ok_or("invalid parameter signature")?;
                    sizes.push(layouts.of_text(ty).map_err(|e| e.to_string())?);
                    fields.push(FieldLayout {
                        name: name.into(),
                        ty: ty.into(),
                        offset: 0,
                    });
                    start = i + 1
                }
                _ => {}
            }
        }
        if depth != 0 {
            return Err("unbalanced brackets in the signature".into());
        }
        let (offsets, layout) = xtype::record(&sizes);
        for (f, off) in fields.iter_mut().zip(offsets) {
            f.offset = off
        }
        let result = xtype::parse(ret)?;
        let result_size = layouts.of(&result).map_err(|e| e.to_string())?.size as usize;
        Ok(Self {
            fields,
            size: layout.size as usize,
            result,
            result_size,
        })
    }
    pub fn matches_properties(&self, props: &Map<String, Value>) -> bool {
        props.len() == self.fields.len() && self.fields.iter().all(|f| props.contains_key(&f.name))
    }
}

pub struct Codec<'a> {
    layouts: Layouts<'a>,
    pub inputs: Vec<Box<[u8]>>,
    remaining: usize,
}

fn name(t: &XType) -> &str {
    match t {
        XType::Named { name, .. } => name,
        XType::Union(_) => "|",
    }
}
fn args(t: &XType) -> &[XType] {
    match t {
        XType::Named { args, .. } | XType::Union(args) => args,
    }
}
fn put(dst: &mut [u8], b: &[u8]) -> Result<(), String> {
    dst.get_mut(..b.len())
        .ok_or("argument slot out of bounds")?
        .copy_from_slice(b);
    Ok(())
}
fn get<const N: usize>(src: &[u8]) -> Result<[u8; N], String> {
    src.get(..N)
        .ok_or("return slot out of bounds")?
        .try_into()
        .map_err(|_| "wrong length of the return slot".into())
}
fn one(obj: &Value) -> Result<(&str, &Value), String> {
    let o = obj
        .as_object()
        .filter(|m| m.len() == 1)
        .ok_or("a choice needs exactly one case")?;
    let (k, v) = o.iter().next().unwrap();
    Ok((k, v))
}
fn block(n: usize) -> Result<Vec<u8>, String> {
    let mut b = Vec::new();
    b.try_reserve_exact(n)
        .map_err(|_| "cannot allocate the tool arguments")?;
    b.resize(n, 0);
    Ok(b)
}
impl<'a> Codec<'a> {
    pub fn new(layouts: Layouts<'a>, remaining: usize) -> Self {
        Self {
            layouts,
            inputs: vec![],
            remaining,
        }
    }
    fn keep(&mut self, bytes: Vec<u8>) -> usize {
        let buf = bytes.into_boxed_slice();
        let addr = buf.as_ptr() as usize;
        debug_assert!(buf.is_empty() || addr.is_multiple_of(8));
        self.inputs.push(buf);
        addr
    }
    fn kind(&self, t: &XType) -> Result<&'a TypeKind, String> {
        let key = t.to_string();
        self.layouts
            .decl(&key)
            .map(|d| &d.kind)
            .ok_or_else(|| format!("the type table has no {key}"))
    }
    fn layout(&mut self, t: &XType) -> Result<Layout, String> {
        self.layouts.of(t).map_err(|e| e.to_string())
    }
    fn boxed(&mut self, t: &XType) -> Result<bool, String> {
        self.layouts.part(t).map(|(_, boxed)| boxed).map_err(|e| e.to_string())
    }
    fn write_part(&mut self, t: &XType, v: &Value, dst: &mut [u8], d: usize) -> Result<(), String> {
        if !self.boxed(t)? {
            return self.write(t, v, dst, d);
        }
        let mut inner = block(self.layout(t)?.size as usize)?;
        self.write(t, v, &mut inner, d)?;
        put(dst, &self.keep(inner).to_le_bytes())
    }
    fn part<'b>(&mut self, t: &XType, src: &'b [u8]) -> Result<Cow<'b, [u8]>, String> {
        if !self.boxed(t)? {
            return Ok(Cow::Borrowed(src));
        }
        let size = self.layout(t)?.size as usize;
        self.copy(usize::from_le_bytes(get(src)?), size).map(Cow::Owned)
    }
    fn payload(&mut self, types: &[XType]) -> Result<usize, String> {
        let ls = types
            .iter()
            .map(|t| self.layouts.part(t).map(|(l, _)| l).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(xtype::tagged(&ls).0 as usize)
    }
    // Map 的宿主内部表示为键值记录序列。表头与 List 相同，零指针表示空。
    fn elements(&mut self, types: &[XType]) -> Result<(usize, usize), String> {
        let ls = types
            .iter()
            .map(|t| self.layout(t))
            .collect::<Result<Vec<_>, _>>()?;
        let (off, l) = xtype::record(&ls);
        Ok((l.size as usize, off.get(1).copied().unwrap_or(0) as usize))
    }
    pub fn encode(&mut self, sig: &Signature, v: &Value) -> Result<Vec<u8>, String> {
        let mut dst = block(sig.size)?;
        self.fields(&sig.fields, v, &mut dst, 0, false)?;
        Ok(dst)
    }
    fn fields(
        &mut self,
        fields: &[FieldLayout],
        v: &Value,
        dst: &mut [u8],
        d: usize,
        members: bool,
    ) -> Result<(), String> {
        // 参数槽里放完整值，只有记录和选择的字段按成员布局写。
        let write = if members { Self::write_part } else { Self::write };
        let o = v.as_object().ok_or("expected an object")?;
        if let Some(k) = o.keys().find(|k| !fields.iter().any(|f| f.name == **k)) {
            return Err(format!("unknown field {k}"));
        }
        for f in fields {
            let t = xtype::parse(&f.ty)?;
            if !o.contains_key(&f.name) && name(&t) != "Option" {
                return Err(format!("missing field {}", f.name));
            }
            write(
                self,
                &t,
                &v[&f.name],
                dst.get_mut(f.offset as usize..)
                    .ok_or("field out of bounds")?,
                d + 1,
            )
            .map_err(|e| format!("{} {e}", f.name))?;
        }
        Ok(())
    }
    fn write(&mut self, t: &XType, v: &Value, dst: &mut [u8], d: usize) -> Result<(), String> {
        if d > 192 {
            return Err("the arguments are nested too deeply".into());
        }
        let a = args(t);
        let k = name(t);
        let string = || v.as_str().ok_or("expected a string");
        macro_rules! int {
            ($ty:ty) => {
                put(
                    dst,
                    &<$ty>::try_from(schema::integer(v).ok_or("expected an integer")?)
                        .map_err(|_| "the integer is out of range for its type")?
                        .to_le_bytes(),
                )
            };
        }
        match k {
            "Bool" => put(dst, &[u8::from(v.as_bool().ok_or("expected a boolean")?)]),
            "I8" => int!(i8),
            "I16" => int!(i16),
            "I32" => int!(i32),
            "I64" => int!(i64),
            "U8" => int!(u8),
            "U16" => int!(u16),
            "U32" => int!(u32),
            "U64" => int!(u64),
            "Tokens" if v.as_u64().is_some() => int!(i64),
            "Duration" => put(
                dst,
                &schema::nanos(string()?)
                    .ok_or("invalid duration")?
                    .to_le_bytes(),
            ),
            "Char" => {
                let mut it = string()?.chars();
                let c = it.next().ok_or("the character is empty")?;
                if it.next().is_some() {
                    return Err("expected a single character".into());
                }
                put(dst, &(c as u32).to_le_bytes())
            }
            "F32" | "F64" => {
                let f = v
                    .as_f64()
                    .filter(|n| n.is_finite())
                    .ok_or("expected a finite number")?;
                if k == "F32" {
                    if !(f as f32).is_finite() {
                        return Err("F32 overflow".into());
                    }
                    put(dst, &(f as f32).to_le_bytes())
                } else {
                    put(dst, &f.to_le_bytes())
                }
            }
            "Unit" | "RangeErr" | "OverBudget" if v.is_null() => Ok(()),
            "String" | "Bytes" => {
                let bytes = if k == "String" {
                    string()?.as_bytes().to_vec()
                } else {
                    STANDARD.decode(string()?).map_err(|_| "invalid Base64")?
                };
                let n = bytes.len();
                put(dst, &self.keep(bytes).to_le_bytes())?;
                put(&mut dst[8..], &n.to_le_bytes())
            }
            "Option" => {
                if v.is_null() {
                    return Ok(());
                }
                put(dst, &1i32.to_le_bytes())?;
                let p = self.payload(a)?;
                self.write_part(&a[0], v, &mut dst[p..], d + 1)
            }
            "Result" | "|" => {
                let (key, value) = one(v)?;
                let i = if k == "Result" {
                    match key {
                        "ok" => 0,
                        "err" => 1,
                        _ => return Err("a Result needs `ok` or `err`".into()),
                    }
                } else {
                    a.iter()
                        .position(|ty| ty.to_string() == key)
                        .ok_or("the error union has no such type")?
                };
                let p = self.payload(a)?;
                put(dst, &(i as i32).to_le_bytes())?;
                self.write_part(&a[i], value, &mut dst[p..], d + 1)
            }
            "List" | "Map" => self.sequence(a, v, dst, d),
            _ => match self.kind(t)? {
                TypeKind::Distinct { base } => self.write(&xtype::parse(base)?, v, dst, d + 1),
                TypeKind::Record { fields, .. } => self.fields(fields, v, dst, d, true),
                TypeKind::Choice { variants, .. } => {
                    let (branch, data) = if let Some(s) = v.as_str() {
                        (s, None)
                    } else {
                        let (s, x) = one(v)?;
                        (s, Some(x))
                    };
                    let (i, var) = variants
                        .iter()
                        .enumerate()
                        .find(|(_, x)| x.name == branch)
                        .ok_or("unknown case")?;
                    put(dst, &(i as i32).to_le_bytes())?;
                    match data {
                        None if var.fields.is_empty() => Ok(()),
                        Some(obj) if !var.fields.is_empty() => {
                            self.fields(&var.fields, obj, dst, d, true)
                        }
                        _ => Err("the case data does not match the declaration".into()),
                    }
                }
            },
        }
    }
    fn sequence(&mut self, a: &[XType], v: &Value, dst: &mut [u8], d: usize) -> Result<(), String> {
        let (stride, off) = self.elements(a)?;
        let strings = a.len() == 2 && name(&a[0]) == "String";
        let n = if strings {
            v.as_object().ok_or("expected an object")?.len()
        } else {
            v.as_array().ok_or("expected an array")?.len()
        };
        if n == 0 {
            return Ok(());
        }
        let mut bytes = block(n.checked_mul(stride).ok_or("the list is too long")?)?;
        if strings {
            for (i, (k, val)) in v.as_object().unwrap().iter().enumerate() {
                let slot = &mut bytes[i * stride..];
                self.write(&a[0], &Value::String(k.clone()), slot, d + 1)?;
                self.write(&a[1], val, &mut slot[off..], d + 1)?;
            }
        } else {
            for (i, x) in v.as_array().unwrap().iter().enumerate() {
                let slot = &mut bytes[i * stride..];
                if a.len() == 1 {
                    self.write(&a[0], x, slot, d + 1)
                        .map_err(|e| format!("[{i}] {e}"))?
                } else {
                    let pair = x
                        .as_array()
                        .filter(|p| p.len() == 2)
                        .ok_or("a map entry must be a pair of key and value")?;
                    self.write(&a[0], &pair[0], slot, d + 1)?;
                    self.write(&a[1], &pair[1], &mut slot[off..], d + 1)?
                }
            }
        }
        let header = [self.keep(bytes), n, n]
            .into_iter()
            .flat_map(usize::to_le_bytes)
            .collect();
        put(dst, &self.keep(header).to_le_bytes())
    }

    // 先复制再解析，不把来自线的任意地址转成 Rust 引用。
    fn copy(&mut self, p: usize, n: usize) -> Result<Vec<u8>, String> {
        self.remaining = self
            .remaining
            .checked_sub(n)
            .ok_or("the tool result is too large to read")?;
        if p == 0 && n != 0 {
            return Err("invalid address in the returned data".into());
        }
        guard::copy_in(p, n).ok_or_else(|| "invalid address in the returned data".into())
    }
    fn object(&mut self, fields: &[FieldLayout], src: &[u8], d: usize) -> Result<Value, String> {
        let mut o = Map::new();
        for f in fields {
            let slot = src
                .get(f.offset as usize..)
                .ok_or("returned field out of bounds")?;
            let ty = xtype::parse(&f.ty)?;
            let data = self.part(&ty, slot)?;
            o.insert(f.name.clone(), self.read(&ty, &data, d + 1)?);
        }
        Ok(Value::Object(o))
    }
    pub fn read(&mut self, t: &XType, src: &[u8], d: usize) -> Result<Value, String> {
        if d > 192 {
            return Err("the returned value is nested too deeply or has a cycle".into());
        }
        self.remaining = self
            .remaining
            .checked_sub(std::mem::size_of::<Value>())
            .ok_or("the returned value is too large")?;
        let a = args(t);
        let k = name(t);
        macro_rules! num {
            ($ty:ty) => {
                <$ty>::from_le_bytes(get(src)?)
            };
        }
        let tag = || get(src).map(u32::from_le_bytes).map(|i| i as usize);
        Ok(match k {
            "Unit" | "RangeErr" | "OverBudget" => Value::Null,
            "Bool" => match num!(u8) {
                0 => false.into(),
                1 => true.into(),
                _ => return Err("invalid boolean in the returned value".into()),
            },
            "I8" => num!(i8).into(),
            "I16" => num!(i16).into(),
            "I32" => num!(i32).into(),
            "I64" => num!(i64).into(),
            "U8" => num!(u8).into(),
            "U16" => num!(u16).into(),
            "U32" => num!(u32).into(),
            "U64" => num!(u64).into(),
            "Tokens" => u64::try_from(num!(i64))
                .map_err(|_| "negative number of tokens")?
                .into(),
            "Duration" => schema::duration(num!(i64)).into(),
            "Char" => char::from_u32(num!(u32))
                .ok_or("invalid Unicode scalar")?
                .to_string()
                .into(),
            "F32" | "F64" => {
                let f = if k == "F32" {
                    num!(f32) as f64
                } else {
                    num!(f64)
                };
                if f.is_nan() {
                    "NaN".into()
                } else if f.is_infinite() {
                    if f.is_sign_negative() {
                        "-Infinity".into()
                    } else {
                        "Infinity".into()
                    }
                } else if k == "F32" {
                    json!(f as f32)
                } else {
                    f.into()
                }
            }
            "String" | "Bytes" => {
                let data = self.copy(num!(usize), usize::from_le_bytes(get(&src[8..])?))?;
                if k == "Bytes" {
                    STANDARD.encode(data).into()
                } else {
                    String::from_utf8(data)
                        .map_err(|_| "a returned string is not UTF-8")?
                        .into()
                }
            }
            "List" | "Map" => self.read_sequence(a, num!(usize), d)?,
            "Preview" => self.read(&a[0], src, d + 1)?,
            "Option" => match tag()? {
                0 => Value::Null,
                1 => {
                    let p = self.payload(a)?;
                    let data = self.part(&a[0], &src[p..])?;
                    self.read(&a[0], &data, d + 1)?
                }
                _ => return Err("invalid Option tag".into()),
            },
            "Result" | "|" => {
                let i = tag()?;
                let branch = a.get(i).ok_or("invalid Result tag")?;
                let key = if k == "Result" {
                    ["ok", "err"][i].to_owned()
                } else {
                    branch.to_string()
                };
                let p = self.payload(a)?;
                let data = self.part(branch, &src[p..])?;
                let value = self.read(branch, &data, d + 1)?;
                json!({(key):value})
            }
            _ => match self.kind(t)? {
                TypeKind::Record { fields, .. } => self.object(fields, src, d)?,
                TypeKind::Distinct { base } => self.read(&xtype::parse(base)?, src, d + 1)?,
                TypeKind::Choice { variants, .. } => {
                    let var = variants.get(tag()?).ok_or("invalid choice tag")?;
                    if var.fields.is_empty() {
                        var.name.clone().into()
                    } else {
                        json!({(var.name.clone()):self.object(&var.fields,src,d)?})
                    }
                }
            },
        })
    }
    /// 程序开头的返回值。签名已经检查过。
    pub fn exit(&mut self, t: &XType, src: &[u8]) -> Result<Exit, String> {
        Ok(match (name(t), args(t)) {
            ("Unit", _) => Exit::Code(0),
            ("I64", _) => Exit::Code(i64::from_le_bytes(get(src)?)),
            (_, a) => {
                let at = self.payload(a)?;
                let slot = src.get(at..).ok_or("return slot out of bounds")?;
                match u32::from_le_bytes(get(src)?) {
                    0 => {
                        let data = self.part(&a[0], slot)?;
                        return self.exit(&a[0], &data);
                    }
                    1 => {
                        let mut text = String::new();
                        let data = self.part(&a[1], slot)?;
                        self.text(&a[1], &data, false, 0, &mut text)?;
                        Exit::Failed(text)
                    }
                    _ => return Err("invalid Result tag".into()),
                }
            }
        })
    }

    /// 插值的写法（types.md 3.2）。`inner` 表示写在别的值里面，字符串要加引号。
    fn text(
        &mut self,
        t: &XType,
        src: &[u8],
        inner: bool,
        d: usize,
        out: &mut String,
    ) -> Result<(), String> {
        if d > 192 {
            return Err("the returned value is nested too deeply or has a cycle".into());
        }
        let a = args(t);
        let k = name(t);
        let at = |offset: usize| src.get(offset..).ok_or("returned field out of bounds");
        let tag = || get(src).map(u32::from_le_bytes).map(|i| i as usize);
        // 分支里的值，没有时只写名字。
        let mut case = |this: &mut Self, name: &str, fields: &[(&XType, usize)]| {
            out.push_str(name);
            for (i, (t, offset)) in fields.iter().enumerate() {
                out.push_str(if i == 0 { "(" } else { ", " });
                let data = this.part(t, at(*offset)?)?;
                this.text(t, &data, true, d + 1, out)?;
            }
            if !fields.is_empty() {
                out.push(')')
            }
            Ok::<(), String>(())
        };
        match k {
            "Unit" => out.push_str("()"),
            "RangeErr" | "OverBudget" => out.push_str(k),
            // 和 std/native 的 fmt_f32、fmt_f64 一样。
            "F32" => match f32::from_le_bytes(get(src)?) {
                x if x.is_nan() => out.push_str("nan"),
                x => out.push_str(&format!("{x:?}")),
            },
            "F64" => match f64::from_le_bytes(get(src)?) {
                x if x.is_nan() => out.push_str("nan"),
                x => out.push_str(&format!("{x:?}")),
            },
            "Tokens" => out.push_str(&format!("{}tok", i64::from_le_bytes(get(src)?))),
            "Duration" => match i64::from_le_bytes(get(src)?) {
                0 => out.push_str("0s"),
                n => out.push_str(&schema::duration(n)),
            },
            "Bytes" => {
                let data = self.copy(
                    usize::from_le_bytes(get(src)?),
                    usize::from_le_bytes(get(at(8)?)?),
                )?;
                out.push_str("0x");
                data.iter().for_each(|b| out.push_str(&format!("{b:02x}")));
            }
            "Bool" | "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" | "Char"
            | "String" => match self.read(t, src, d)? {
                Value::String(s) if inner && k == "String" => out.push_str(&format!("\"{s}\"")),
                Value::String(s) => out.push_str(&s),
                v => out.push_str(&v.to_string()),
            },
            "List" | "Map" => {
                let (stride, off) = self.elements(a)?;
                let (bytes, n) = self.items(usize::from_le_bytes(get(src)?), stride, 1)?;
                out.push(if a.len() == 1 { '[' } else { '{' });
                for i in 0..n {
                    let item = &bytes[i * stride..(i + 1) * stride];
                    if i != 0 {
                        out.push_str(", ")
                    }
                    self.text(&a[0], item, true, d + 1, out)?;
                    if let Some(value) = a.get(1) {
                        out.push_str(": ");
                        self.text(value, &item[off..], true, d + 1, out)?;
                    }
                }
                out.push(if a.len() == 1 { ']' } else { '}' });
            }
            "Preview" => self.text(&a[0], src, inner, d + 1, out)?,
            "Option" | "Result" => {
                let p = self.payload(a)?;
                let (name, value) = match (k, tag()?) {
                    ("Option", 0) => ("none", None),
                    ("Option", 1) => ("some", Some(&a[0])),
                    ("Result", 0) => ("ok", Some(&a[0])),
                    ("Result", 1) => ("err", Some(&a[1])),
                    _ => return Err(format!("invalid {k} tag")),
                };
                let fields: Vec<_> = value.into_iter().map(|t| (t, p)).collect();
                case(self, name, &fields)?
            }
            "|" => {
                let p = self.payload(a)?;
                let branch = a.get(tag()?).ok_or("invalid union tag")?;
                let data = self.part(branch, at(p)?)?;
                self.text(branch, &data, inner, d + 1, out)?
            }
            _ => match self.kind(t)? {
                TypeKind::Distinct { base } => {
                    self.text(&xtype::parse(base)?, src, inner, d + 1, out)?
                }
                TypeKind::Record { fields, .. } => {
                    out.push_str(k.rsplit('.').next().unwrap_or(k));
                    out.push_str(" { ");
                    for (i, f) in fields.iter().enumerate() {
                        if i != 0 {
                            out.push_str(", ")
                        }
                        out.push_str(&f.name);
                        out.push_str(": ");
                        let slot = at(f.offset as usize)?;
                        let ty = xtype::parse(&f.ty)?;
                        let data = self.part(&ty, slot)?;
                        self.text(&ty, &data, true, d + 1, out)?;
                    }
                    out.push_str(" }");
                }
                TypeKind::Choice { variants, .. } => {
                    let v = variants.get(tag()?).ok_or("invalid choice tag")?;
                    let types = v
                        .fields
                        .iter()
                        .map(|f| Ok((xtype::parse(&f.ty)?, f.offset as usize)))
                        .collect::<Result<Vec<_>, String>>()?;
                    let fields: Vec<_> = types.iter().map(|(t, o)| (t, *o)).collect();
                    case(self, &v.name, &fields)?
                }
            },
        }
        Ok(())
    }

    /// 列表或映射的各项，连同项数。`cost` 是每项至少占多少预算。
    fn items(
        &mut self,
        ptr: usize,
        stride: usize,
        cost: usize,
    ) -> Result<(Vec<u8>, usize), String> {
        if ptr == 0 {
            return Ok((vec![], 0));
        }
        let header = self.copy(ptr, 24)?;
        let n = usize::from_le_bytes(get(&header[8..])?);
        let cap = usize::from_le_bytes(get(&header[16..])?);
        if n > cap || n > self.remaining / cost {
            return Err("invalid list length, or the list is too long".into());
        }
        let data = usize::from_le_bytes(get(&header)?);
        let size = n.checked_mul(stride).ok_or("list length overflow")?;
        Ok((self.copy(data, size)?, n))
    }
    fn read_sequence(&mut self, a: &[XType], ptr: usize, d: usize) -> Result<Value, String> {
        let (stride, off) = self.elements(a)?;
        let (bytes, n) = self.items(ptr, stride, std::mem::size_of::<Value>())?;
        let mut items = vec![];
        let mut map = Map::new();
        let strings = a.len() == 2 && name(&a[0]) == "String";
        for i in 0..n {
            let item = &bytes[i * stride..(i + 1) * stride];
            let key = self.read(&a[0], item, d + 1)?;
            if a.len() == 1 {
                items.push(key);
                continue;
            }
            let value = self.read(&a[1], &item[off..], d + 1)?;
            if strings {
                if map
                    .insert(key.as_str().ok_or("invalid map key")?.into(), value)
                    .is_some()
                {
                    return Err("a returned map has a duplicate key".into());
                }
            } else {
                items.push(Value::Array(vec![key, value]))
            }
        }
        Ok(if strings {
            Value::Object(map)
        } else {
            Value::Array(items)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x_xir::{TypeDecl, TypeTable, Variant};

    fn field(name: &str, ty: &str, offset: u64) -> FieldLayout {
        FieldLayout { name: name.into(), ty: ty.into(), offset }
    }
    fn record(name: &str, size: u64, fields: Vec<FieldLayout>) -> TypeDecl {
        TypeDecl { name: name.into(), pos: Default::default(), kind: TypeKind::Record { size, align: 8, fields } }
    }
    fn sample() -> TypeTable {
        TypeTable::new(vec![
            record("Node", 24, vec![field("value", "I64", 0), field("next", "Option[Node]", 8)]),
            TypeDecl {
                name: "Expr".into(), pos: Default::default(),
                kind: TypeKind::Choice { size: 24, align: 8, variants: vec![
                    Variant { name: "num".into(), fields: vec![field("value", "I64", 8)] },
                    Variant { name: "add".into(), fields: vec![field("left", "Expr", 8), field("right", "Expr", 16)] },
                ] },
            },
            record("Doc", 24, vec![field("root", "Expr", 0), field("name", "String", 8)]),
            record("A", 16, vec![field("b", "Option[B]", 0)]),
            record("B", 16, vec![field("a", "Option[A]", 0)]),
            record("Tree", 8, vec![field("kids", "List[Tree]", 0)]),
            TypeDecl { name: "Link".into(), kind: TypeKind::Distinct { base: "Node".into() }, pos: Default::default() },
            record("Holder", 8, vec![field("link", "Link", 0)]),
        ])
    }

    fn slot(codec: &mut Codec, ty: &str, value: &Value) -> Vec<u8> {
        let sig = Signature::parse(&format!("(x: {ty}) -> {ty}"), &mut codec.layouts).unwrap();
        let data = codec.encode(&sig, &json!({"x":value})).unwrap();
        assert_eq!(data.len(), sig.result_size);
        assert_eq!(&codec.read(&sig.result, &data, 0).unwrap(), value);
        data
    }

    #[test]
    fn recursive_arguments_and_results() {
        let table = sample();
        let mut c = Codec::new(table.layouts(), 1 << 20);
        let node = json!({"value":1, "next":{"value":2, "next":null}});
        let expr = json!({"add":{"left":{"num":{"value":3}}, "right":{"num":{"value":4}}}});
        let doc = json!({"root":expr, "name":"xy"});
        let tail = [2u64, 0, 0];
        let head = [1u64, 1, tail.as_ptr() as u64];
        let (left, right) = ([0u64, 3, 0], [0u64, 4, 0]);
        let sum = [1u64, left.as_ptr() as u64, right.as_ptr() as u64];
        let root = [sum.as_ptr() as u64, b"xy".as_ptr() as u64, 2];
        for (ty, data, want) in [("Node", &head, &node), ("Expr", &sum, &expr), ("Doc", &root, &doc)] {
            let bytes = data.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
            assert_eq!(&c.read(&xtype::parse(ty).unwrap(), &bytes, 0).unwrap(), want);
        }

        let words = |b: &[u8]| b.chunks_exact(8).map(|s| u64::from_le_bytes(get(s).unwrap())).collect::<Vec<_>>();
        let indirect = |p: u64| words(&guard::copy_in(p as usize, 24).unwrap());
        let n = slot(&mut c, "Node", &node);
        assert_eq!(n.len(), 24);
        assert_eq!(&words(&n)[..2], &[1, 1]);
        assert_eq!(indirect(words(&n)[2]), tail);
        let mut text = String::new();
        c.text(&xtype::parse("Node").unwrap(), &n, false, 0, &mut text).unwrap();
        assert_eq!(text, "Node { value: 1, next: some(Node { value: 2, next: none }) }");
        let e = words(&slot(&mut c, "Expr", &expr));
        let d = words(&slot(&mut c, "Doc", &doc));
        assert_eq!(d.len(), 3);
        assert_eq!(d[2], 2);
        assert_eq!(guard::copy_in(d[1] as usize, 2).unwrap(), b"xy");
        for value in [e, indirect(d[0])] {
            assert_eq!(value.len(), 3);
            assert_eq!(value[0], 1);
            assert_eq!(indirect(value[1]), left);
            assert_eq!(indirect(value[2]), right);
        }
        let list = slot(&mut c, "List[Node]", &json!([node, node]));
        let header = indirect(words(&list)[0]);
        let rows = guard::copy_in(header[0] as usize, 48).unwrap();
        assert_eq!(words(&rows)[3], 1);
        for (ty, value) in [
            ("A", json!({"b":{"a":null}})), ("B", json!({"a":{"b":null}})),
            ("Tree", json!({"kids":[{"kids":[]}]})), ("Holder", json!({"link":node})),
            ("Map[String, Node]", json!({"a":node})),
            ("Result[Node, I64]", json!({"ok":node})),
        ] {
            slot(&mut c, ty, &value);
        }
        let union = slot(&mut c, "Node | I64", &json!({"Node":node}));
        let mut shown = String::new();
        c.text(&xtype::parse("Node | I64").unwrap(), &union, false, 0, &mut shown).unwrap();
        assert_eq!(shown, text);
        let result = "Result[I64, Node]";
        let data = slot(&mut c, result, &json!({"err":node}));
        assert_eq!(c.exit(&xtype::parse(result).unwrap(), &data).unwrap(), Exit::Failed(text));
    }

    #[test]
    fn invalid_box_addresses_and_cycle() {
        x_runtime::thread("read-cycle").spawn(|| {
            let table = sample();
            let mut c = Codec::new(table.layouts(), 1 << 20);
            let t = xtype::parse("Node").unwrap();
            let mut data = [0; 24];
            data[8] = 1;
            for p in [0usize, 8] {
                data[16..].copy_from_slice(&p.to_le_bytes());
                assert_eq!(c.read(&t, &data, 0).unwrap_err(), "invalid address in the returned data");
            }
            let p = data.as_ptr() as usize;
            data[16..].copy_from_slice(&p.to_le_bytes());
            assert_eq!(c.read(&t, &data, 0).unwrap_err(), "the returned value is nested too deeply or has a cycle");
            c.remaining = 23;
            assert_eq!(c.part(&t, &data[16..]).unwrap_err(), "the tool result is too large to read");
        }).unwrap().join().unwrap();
    }
}
