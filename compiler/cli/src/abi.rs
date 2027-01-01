//! x abi：离线检查 C 声明并生成指定目标的布局、X 值类型或 C11 断言。
use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;
use std::process::ExitCode;
use x_xir::c_layout::{self, Layout, Target};

mod binding;
mod functions;
use functions::{Function, Prototype};

const USAGE: &str =
    "usage: x abi <declaration.json> --target <x86_64-pc-windows-msvc|x86_64-unknown-linux-gnu> [--emit json|x|c-check|c-header | --bind <request.json> <library.json>]";

pub fn run(args: &[String]) -> ExitCode {
    let mut path = None;
    let mut target = None;
    let mut emit = None;
    let mut bind = None;
    let mut args = args.iter().map(String::as_str);
    let usage = || {
        eprintln!("{USAGE}");
        ExitCode::from(2)
    };
    while let Some(arg) = args.next() {
        match arg {
            "--target" if target.is_none() => {
                let Some(t) = args.next() else { return usage() };
                match t.parse::<Target>() {
                    Ok(t) => target = Some(t),
                    Err(e) => {
                        eprintln!("{e}");
                        return usage();
                    }
                }
            }
            "--bind" if bind.is_none() && emit.is_none() => {
                let (Some(request), Some(offer)) = (args.next(), args.next()) else {
                    return usage();
                };
                if request.starts_with('-') || offer.starts_with('-') {
                    return usage();
                }
                bind = Some((request, offer));
            }
            "--emit" if emit.is_none() && bind.is_none() => match args.next() {
                Some(e @ ("x" | "json" | "c-check" | "c-header")) => emit = Some(e),
                _ => return usage(),
            },
            p if !p.starts_with('-') && path.is_none() => path = Some(p),
            _ => return usage(),
        }
    }
    let (Some(path), Some(target)) = (path, target) else {
        return usage();
    };
    let text = match crate::read(Path::new(path)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let files = if let Some((a, b)) = bind {
        let read = |name: &str| crate::read(Path::new(name)).map_err(|e| eprintln!("{e}"));
        let Ok(request) = read(a) else {
            return ExitCode::from(2);
        };
        let Ok(offer) = read(b) else {
            return ExitCode::from(2);
        };
        Some((request, offer))
    } else {
        None
    };
    let inputs = files.as_ref().map(|(a, b)| {
        (
            a.trim_start_matches('\u{feff}'),
            b.trim_start_matches('\u{feff}'),
        )
    });
    let parsed: Result<Object<Manifest>, _> =
        serde_json::from_str(text.trim_start_matches('\u{feff}'));
    match parsed
        .map_err(|e| format!("the C declaration is malformed: {e}"))
        .and_then(|Object(m)| generate(m, target, emit.unwrap_or("json"), inputs))
    {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{path}: {e}");
            ExitCode::FAILURE
        }
    }
}

// Serde 的结构默认也接受按字段顺序排列的数组。这里每一层都必须写出成员名。
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Named<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
            type Value = Object<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(Named(std::marker::PhantomData))
    }
}

fn objects<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Vec::<Object<T>>::deserialize(d)?
        .into_iter()
        .map(|v| v.0)
        .collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    #[serde(deserialize_with = "objects")]
    records: Vec<Record>,
    #[serde(default, deserialize_with = "function_list")]
    functions: Option<Vec<Function>>,
}

fn function_list<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<Function>>, D::Error> {
    objects(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    name: String,
    #[serde(default, deserialize_with = "present")]
    x_name: Option<String>,
    #[serde(deserialize_with = "objects")]
    fields: Vec<Field>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    name: String,
    #[serde(default, deserialize_with = "present")]
    x_name: Option<String>,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default, deserialize_with = "present")]
    count: Option<u64>,
}

// 可选字段可以省略。明确写 null 不能把数组悄悄变成标量。
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl Record {
    fn x_name(&self) -> &str {
        self.x_name.as_deref().unwrap_or(&self.name)
    }
}
impl Field {
    fn x_name(&self) -> &str {
        self.x_name.as_deref().unwrap_or(&self.name)
    }
}

fn identifier(s: &str) -> bool {
    s.len() <= 128
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn validate_names<'a>(
    names: impl Iterator<Item = (&'a str, &'a str)>,
    at: &str,
) -> Result<(), String> {
    const C_KEYWORDS: &str = "auto break case char const continue default do double else enum extern float for goto if inline int long register restrict return short signed sizeof static struct switch typedef union unsigned void volatile while";
    let mut c_seen = HashSet::new();
    let mut x_seen = HashSet::new();
    for (c, x) in names {
        if !identifier(c) || C_KEYWORDS.split_whitespace().any(|k| k == c) {
            return Err(format!("{at}: invalid C name {c:?}"));
        }
        if !identifier(x) || x_syntax::token::Kw::from_str(x).is_some() {
            return Err(format!("{at}.{c}: invalid X name {x:?}; give another one with x_name"));
        }
        if !c_seen.insert(c) || !x_seen.insert(x) {
            return Err(format!("{at}: duplicate C name {c} or X name {x}"));
        }
    }
    Ok(())
}

struct Member {
    layout: Layout,
    x_type: String,
}

struct Resolved {
    layout: Layout,
    members: Vec<Member>,
    offsets: Vec<u64>,
    depth: usize,
}

type Table<'a> = HashMap<&'a str, Resolved>;

// 记录可以前向引用。同一类型只计算一次，检查完整的依赖深度，包括复用的子树。
fn resolve<'a>(
    r: &'a Record,
    target: Target,
    records: &HashMap<&str, &'a Record>,
    done: &mut Table<'a>,
    visiting: &mut HashSet<&'a str>,
) -> Result<(), String> {
    if done.contains_key(r.name.as_str()) {
        return Ok(());
    }
    if !visiting.insert(&r.name) {
        return Err(format!("struct {} contains itself by value", r.name));
    }
    let deep = || format!("struct {} is nested more than 50 levels deep", r.name);
    if visiting.len() > 50 {
        return Err(deep());
    }
    let mut depth = 1;
    let mut members = Vec::new();
    for f in &r.fields {
        let at = || format!("{}.{}", r.name, f.name);
        let (mut layout, x) = if let Some(s) = target.scalar(&f.ty) {
            s
        } else {
            let child = records
                .get(f.ty.as_str())
                .ok_or_else(|| format!("{}: undeclared or unsupported C type {:?}", at(), f.ty))?;
            resolve(child, target, records, done, visiting)?;
            let resolved = &done[f.ty.as_str()];
            depth = depth.max(resolved.depth + 1);
            if depth > 50 {
                return Err(deep());
            }
            (resolved.layout, child.x_name())
        };
        let x_type = if let Some(count) = f.count {
            layout = layout.array(count).map_err(|e| format!("{}: {e}", at()))?;
            format!("List[{x}] len {count}..={count}")
        } else {
            x.to_owned()
        };
        members.push(Member { layout, x_type });
    }
    let fields: Vec<_> = members.iter().map(|m| m.layout).collect();
    let (layout, offsets) = c_layout::record(&fields).map_err(|e| format!("{}: {e}", r.name))?;
    visiting.remove(r.name.as_str());
    done.insert(
        &r.name,
        Resolved {
            layout,
            members,
            offsets,
            depth,
        },
    );
    Ok(())
}

fn generate(
    m: Manifest,
    target: Target,
    emit: &str,
    bind: Option<(&str, &str)>,
) -> Result<String, String> {
    let funcs = match (m.version, m.functions.as_deref()) {
        (1, None) if !m.records.is_empty() => &[][..],
        (1, None) => return Err("records cannot be empty".into()),
        (1, Some(_)) => return Err("function declarations need version 2".into()),
        (2, Some(fs)) if !fs.is_empty() => fs,
        (2, _) => return Err("version 2 needs a functions array that is not empty".into()),
        _ => return Err(format!("declaration version {} is not supported", m.version)),
    };
    if !funcs.is_empty() && m.records.iter().any(|r| r.x_name() == "NativeApi") {
        return Err("a struct has the same name as the generated interface NativeApi; give another one with x_name".into());
    }
    let names = m.records.iter().map(|r| (r.name.as_str(), r.x_name()));
    validate_names(
        names.chain(funcs.iter().map(|f| (f.name.as_str(), f.x_name()))),
        "records/functions",
    )?;
    let mut records = HashMap::new();
    for r in &m.records {
        if target.scalar(&r.name).is_some() || x_sema::prelude::contains(r.x_name()) {
            return Err(format!("{} clashes with a built-in type or name", r.name));
        }
        validate_names(
            r.fields.iter().map(|f| (f.name.as_str(), f.x_name())),
            &r.name,
        )?;
        records.insert(r.name.as_str(), r);
    }
    let mut table = Table::new();
    let mut visiting = HashSet::new();
    for r in &m.records {
        resolve(r, target, &records, &mut table, &mut visiting)?;
    }
    let signatures = funcs
        .iter()
        .map(|f| f.resolve(target, &records))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some((request, offer)) = bind {
        let layout = report(target, &m.records, &table, &signatures);
        x_records(target, &m.records, &table, &signatures)?;
        return binding::plan(target, &signatures, &layout, request, offer);
    }
    match emit {
        "c-header" => Ok(header(target, &m.records, &table, &signatures)),
        "x" => x_records(target, &m.records, &table, &signatures),
        "c-check" => {
            let mut out = assertions(target, &m.records, &table);
            for f in &signatures {
                writeln!(
                    out,
                    "_Static_assert(_Generic(&{}, {}: 1, default: 0), \"{} prototype\");",
                    f.name, f.c_type, f.name
                )
                .unwrap();
            }
            Ok(out)
        }
        _ => Ok(report(target, &m.records, &table, &signatures)),
    }
}

fn report(
    target: Target,
    records: &[Record],
    table: &Table,
    signatures: &[Prototype<'_>],
) -> String {
    let records: Vec<_> = records
        .iter()
        .map(|r| {
            let item = &table[r.name.as_str()];
            let fields: Vec<_> = r
                .fields
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let member = &item.members[i];
                    json!({
                        "name": f.name, "type": f.ty, "count": f.count, "offset": item.offsets[i],
                        "size": member.layout.size, "align": member.layout.align,
                        "x_name": f.x_name(), "x_type": member.x_type,
                    })
                })
                .collect();
            json!({
                "name": r.name, "x_name": r.x_name(), "size": item.layout.size,
                "align": item.layout.align, "fields": fields,
            })
        })
        .collect();
    let mut report = json!({"version":1, "target":target.triple(), "records":records});
    if !signatures.is_empty() {
        report["version"] = json!(2);
        report["functions"] = json!(signatures);
    }
    format!("{report:#}\n")
}

fn x_records(
    target: Target,
    records: &[Record],
    table: &Table,
    signatures: &[Prototype<'_>],
) -> Result<String, String> {
    let mut out = format!(
        "// X value type of {}. Convert it field by field across the C boundary.\n",
        target.triple()
    );
    for r in records {
        let item = &table[r.name.as_str()];
        writeln!(
            out,
            "\n/// C struct {}, size {} bytes, alignment {} bytes.",
            r.name, item.layout.size, item.layout.align
        )
        .unwrap();
        writeln!(out, "pub record {} {{", r.x_name()).unwrap();
        for (i, (field, member)) in r.fields.iter().zip(&item.members).enumerate() {
            writeln!(
                out,
                "    /// C field {}, offset {} bytes, size {} bytes.",
                field.name, item.offsets[i], member.layout.size
            )
            .unwrap();
            writeln!(out, "    {}: {}", field.x_name(), member.x_type).unwrap();
        }
        out.push_str("}\n");
    }
    if !signatures.is_empty() {
        out.push_str(
            "\n/// Interface of the local C adapter. It must be bound and allowed separately before use.\npub interface NativeApi @1 {\n",
        );
        for f in signatures {
            let Some(sig) = &f.x_signature else {
                return Err(format!(
                    "{} has a callback, so only its layout and the C11 check can be generated; X callbacks are not supported yet",
                    f.name
                ));
            };
            writeln!(out, "    /// Call the C function {}.\n    {sig}", f.name).unwrap();
        }
        out.push_str("}\n");
    }
    if let Some(d) = x_sema::check_generated(out.clone())
        .into_iter()
        .find(|d| !d.is_warning())
    {
        return Err(format!(
            "line {} of the generated X does not pass the check: {} {}",
            d.line, d.code, d.message
        ));
    }
    x_fmt::format(&out).map_err(|e| format!("could not format the X records: {e:?}"))
}

// 输出独立的 C11 声明头。导出符号由适配器实现，不是 X 线的入口地址。
fn header(
    target: Target,
    records: &[Record],
    table: &Table,
    signatures: &[Prototype<'_>],
) -> String {
    let mut out = String::from("/* Generated C11 declarations. */\n#pragma once\n");
    out.push_str(&target_check(target));
    // resolve 已检查了无环性。稳定排序保证同深度保持原声明顺序。
    let mut sorted: Vec<_> = records.iter().collect();
    sorted.sort_by_key(|r| table[r.name.as_str()].depth);
    for r in sorted {
        out.push_str("\ntypedef struct {\n");
        for f in &r.fields {
            write!(out, "    {} {}", f.ty, f.name).unwrap();
            if let Some(count) = f.count {
                write!(out, "[{count}]").unwrap();
            }
            out.push_str(";\n");
        }
        writeln!(out, "}} {};", r.name).unwrap();
    }
    for f in signatures {
        writeln!(out, "extern {};", f.declaration).unwrap();
    }
    out.push_str(&layout_checks(records, table));
    out
}

// 声明名经过白名单检查，类型只能来自已知标量或已核验的 typedef。
fn assertions(target: Target, records: &[Record], table: &Table) -> String {
    let mut out = String::from("/* Include the original declarations first. */\n");
    out.push_str(&target_check(target));
    out.push_str(&layout_checks(records, table));
    out
}

fn target_check(target: Target) -> String {
    let guard = match target {
        Target::WindowsX64 => {
            "defined(_WIN32) && defined(_MSC_VER) && defined(_M_X64) && !defined(_M_ARM64EC)"
        }
        Target::LinuxX64 => "defined(__linux__) && defined(__x86_64__) && !defined(__ILP32__)",
    };
    let mut out = format!(
        "#include <stddef.h>\n#include <stdint.h>\n#include <limits.h>\n#if !({guard})\n#error Expected {}\n#endif\n",
        target.triple()
    );
    out.push_str("_Static_assert(CHAR_BIT == 8 && sizeof(void *) == 8, \"data model\");\n");
    out
}

fn layout_checks(records: &[Record], table: &Table) -> String {
    let mut out = String::new();
    for r in records {
        let name = &r.name;
        let item = &table[name.as_str()];
        writeln!(
            out,
            "_Static_assert(sizeof({name}) == {}, \"{name} size\");",
            item.layout.size
        )
        .unwrap();
        writeln!(
            out,
            "_Static_assert(_Alignof({name}) == {}, \"{name} alignment\");",
            item.layout.align
        )
        .unwrap();
        for (i, (f, offset)) in r.fields.iter().zip(&item.offsets).enumerate() {
            let field = &f.name;
            let ty = &f.ty;
            let ptr = f
                .count
                .map_or_else(|| format!("{ty} *"), |n| format!("{ty} (*)[{n}]"));
            writeln!(
                out,
                "_Static_assert(offsetof({name}, {field}) == {offset}, \"{name}.{field} offset\");"
            )
            .unwrap();
            let size = item.members[i].layout.size;
            writeln!(
                out,
                "_Static_assert(sizeof((({name} *)0)->{field}) == {size}, \"{name}.{field} size\");"
            )
            .unwrap();
            writeln!(
                out,
                "_Static_assert(_Generic(&(({name} *)0)->{field}, {ptr}: 1, default: 0), \"{name}.{field} type\");"
            )
            .unwrap();
        }
    }
    out
}
