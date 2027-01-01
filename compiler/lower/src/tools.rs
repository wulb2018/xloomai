//! 工具说明（spec/agent.md 第 1–3 节）：从线的 `tool` 生成给模型看的 JSON。
//!
//! 每根线一项：线的说明和它的工具。每个工具的参数和结果写成 JSON Schema，编码按 agent.md 第 2 节，
//! 参数类型上的范围和长度限制按第 3 节写进 Schema。

use x_sema::check::{Ctx, Query};
use x_sema::load::FileId;
use x_sema::resolve::DefKind;
use x_sema::ty::{IntK, Ty, TypeId};
use x_sema::Program;
use x_syntax::ast::{Doc, Effect, ItemKind, MemberKind, Refine, RefineKind, Type};
use x_syntax::diag::json_str;

use crate::layout::{sym, Types};

/// 一根线的工具说明。
pub struct StrandTools {
    /// 线的全名（与镜像的单元名相同）。
    pub unit: String,
    /// agent.md 第 1 节 `strands` 数组的一项。
    pub json: String,
    /// 工具的个数。
    pub tools: usize,
    /// 线在源码里的名字。
    pub name: String,
    /// 线所在的源文件。
    pub path: std::path::PathBuf,
}

/// 选中的文件里每根线的工具说明，按文件、声明的顺序。调用方应先确认检查没有错误。
pub fn describe(p: &Program) -> Vec<StrandTools> {
    describe_files(p, &p.selected, false)
}

/// 同 [`describe`]，再加上根包依赖的包里的线（`x build` 给它们的镜像配工具说明）。
pub fn describe_built(p: &Program) -> Vec<StrandTools> {
    let mut files = p.selected.clone();
    files.extend(crate::dep_files(p));
    describe_files(p, &files, false)
}

/// 同 [`describe_built`]，再加上测试文件里的线：假的提供方也可以有工具，测试用它们摆弄假的外界
/// （`x test` 给镜像配工具说明；快照不含它们，用 [`describe`]）。
pub fn describe_tested(p: &Program) -> Vec<StrandTools> {
    let mut files = p.selected.clone();
    files.extend(crate::dep_files(p));
    // 标准库里现成的假的提供方。
    if let Some(&m) = p.world.std_mods.get("testing") {
        files.extend(&p.world.modules[m].files);
    }
    describe_files(p, &files, true)
}

fn describe_files(p: &Program, files: &[FileId], tests: bool) -> Vec<StrandTools> {
    let w = &p.world;
    let ctx = Ctx::new(w, &p.tables);
    let mut tys = Types::new(Query::new(&ctx));
    let mut out = Vec::new();
    for &f in files {
        let file = &w.files[f];
        if (file.test && !tests) || p.tables.get(file.module).is_none_or(|t| t.is_none()) {
            continue;
        }
        let Some(ast) = &file.ast else { continue };
        let module = sym(&w.modules[file.module].name);
        for item in &ast.items {
            let ItemKind::Strand(s) = &item.kind else { continue };
            let unit = format!("{module}.{}", s.name.name);
            let mut tools = Vec::new();
            for m in &s.members {
                let MemberKind::Tool(t) = &m.kind else { continue };
                let sig = tys.q.member_sig(f, &m.kind);
                let names: Vec<&str> = t.params.iter().map(|p| p.name.name.as_str()).collect();
                let (desc, pdocs) = split_doc(m.doc.as_ref(), &names);
                let mut g = Gen { tys: &mut tys, defs: Vec::new(), stack: Vec::new(), done: Vec::new() };
                // 参数：一个对象，每个参数一个属性。
                let mut props = Vec::new();
                let mut required = Vec::new();
                for (k, (name, ty)) in sig.params.iter().enumerate() {
                    let ast_ty = &t.params[k].ty;
                    let mut sch = g.schema(ty, Some(ast_ty));
                    let mut d = pdocs.iter().find(|(n, _)| n == name).map(|(_, d)| d.clone());
                    if let (Some(r), Ty::Bytes) = (refine_of(ast_ty), ty) {
                        let note = format!(" (length in bytes: {})", range_text(r));
                        d = Some((d.unwrap_or_default() + &note).trim_start().to_string());
                    }
                    if let Some(d) = d {
                        set(&mut sch, "description", J::Str(d));
                    }
                    if !matches!(ty, Ty::Opt(_)) {
                        required.push(J::Str(name.clone()));
                    }
                    props.push((name.clone(), sch));
                }
                let mut input = J::Obj(vec![
                    ("type".into(), J::Str("object".into())),
                    ("properties".into(), J::Obj(props)),
                    ("required".into(), J::Arr(required)),
                    ("additionalProperties".into(), J::Bool(false)),
                ]);
                g.finish(&mut input);
                let mut g = Gen { tys: &mut tys, defs: Vec::new(), stack: Vec::new(), done: Vec::new() };
                let mut output = g.schema(&sig.ret, None);
                g.finish(&mut output);
                let mut effects = Vec::new();
                for (e, name) in [(Effect::Fire, "fire"), (Effect::Pay, "pay"), (Effect::Reweave, "reweave")] {
                    if t.uses.contains(&e) {
                        effects.push(J::Str(name.into()));
                    }
                }
                let params: Vec<String> = sig.params.iter().map(|(n, ty)| format!("{n}: {}", tys.canon(ty))).collect();
                let signature = format!("({}) -> {}", params.join(", "), tys.canon(&sig.ret));
                tools.push(J::Obj(vec![
                    ("name".into(), J::Str(t.name.name.clone())),
                    ("description".into(), J::Str(desc)),
                    ("input_schema".into(), input),
                    ("output_schema".into(), output),
                    ("preview".into(), J::Bool(matches!(sig.ret, Ty::Preview(_)))),
                    ("effects".into(), J::Arr(effects)),
                    ("signature".into(), J::Str(signature)),
                ]));
            }
            let (desc, _) = split_doc(item.doc.as_ref(), &[]);
            let n = tools.len();
            let obj = J::Obj(vec![
                ("strand".into(), J::Str(unit.clone())),
                ("version".into(), J::Num(s.version.to_string())),
                ("description".into(), J::Str(desc)),
                ("tools".into(), J::Arr(tools)),
            ]);
            out.push(StrandTools { unit, json: obj.print(0), tools: n, name: s.name.name.clone(), path: file.path.clone() });
        }
    }
    out
}

/// 几根线的说明合成 agent.md 第 1 节的整个对象。
pub fn document(strands: &[StrandTools]) -> String {
    let mut s = String::from("{\n  \"strands\": [");
    for (k, st) in strands.iter().enumerate() {
        s.push_str(if k == 0 { "\n    " } else { ",\n    " });
        s.push_str(&st.json.replace('\n', "\n    "));
    }
    s.push_str(if strands.is_empty() { "]\n}\n" } else { "\n  ]\n}\n" });
    s
}

// ------------------------------------------------------------ 文档注释

/// 文档注释拆成说明和参数的说明（`参数名: 说明` 的行）。`params` 是这个声明的参数名。
fn split_doc(doc: Option<&Doc>, params: &[&str]) -> (String, Vec<(String, String)>) {
    let Some(d) = doc else { return (String::new(), Vec::new()) };
    let mut paras: Vec<Vec<&str>> = vec![Vec::new()];
    let mut pdocs = Vec::new();
    for line in &d.lines {
        let line = line.trim_end();
        if let Some((name, rest)) = line.split_once(':') {
            if params.contains(&name) && !rest.starts_with("//") {
                pdocs.push((name.to_string(), rest.trim().to_string()));
                continue;
            }
        }
        if line.trim().is_empty() {
            if !paras.last().is_some_and(|p| p.is_empty()) {
                paras.push(Vec::new());
            }
        } else if let Some(p) = paras.last_mut() {
            p.push(line.trim());
        }
    }
    let text: Vec<String> = paras.into_iter().filter(|p| !p.is_empty()).map(|p| join_lines(&p)).collect();
    (text.join("\n\n"), pdocs)
}

/// 一段里的几行连起来：两边都是 ASCII 时加一个空格，中文之间不加。
fn join_lines(lines: &[&str]) -> String {
    let mut s = String::new();
    for l in lines {
        if let (Some(a), Some(b)) = (s.chars().last(), l.chars().next()) {
            if a.is_ascii() && b.is_ascii() {
                s.push(' ');
            }
        }
        s.push_str(l);
    }
    s
}

// ------------------------------------------------------------ 限制

/// 源码里 `名字[参数, ...]` 的第 `i` 个参数（名字对得上时）。
pub(crate) fn arg_of<'t>(a: Option<&'t Type>, name: &str, i: usize) -> Option<&'t Type> {
    let [one] = a?.terms.as_slice() else { return None };
    if one.path.last()?.name != name {
        return None;
    }
    one.args.get(i)
}

pub(crate) fn refine_of(t: &Type) -> Option<&Refine> {
    match t.terms.as_slice() {
        [one] => one.refine.as_ref(),
        _ => None,
    }
}

pub(crate) fn range_text(r: &Refine) -> String {
    format!("{}{}{}", r.lo, if r.inclusive { "..=" } else { ".." }, r.hi)
}

/// 整数字面量（可能带 `-`、`_`、`0x` / `0o` / `0b`）的值。
pub(crate) fn int_lit(s: &str) -> Option<i128> {
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let s = s.replace('_', "");
    let v = if let Some(h) = s.strip_prefix("0x") {
        i128::from_str_radix(h, 16).ok()?
    } else if let Some(o) = s.strip_prefix("0o") {
        i128::from_str_radix(o, 8).ok()?
    } else if let Some(b) = s.strip_prefix("0b") {
        i128::from_str_radix(b, 2).ok()?
    } else {
        s.parse().ok()?
    };
    Some(if neg { -v } else { v })
}

/// 限制里写的下限和上限（都含）。大到放不下的数按最大的算。
fn bounds(r: &Refine) -> Option<(i128, i128)> {
    let num = |s: &str| {
        let whole = s.trim_start_matches('-').chars().all(|c| c.is_ascii_digit() || c == '_');
        int_lit(s).or_else(|| whole.then_some(if s.starts_with('-') { i128::MIN } else { i128::MAX }))
    };
    let (lo, hi) = (num(&r.lo)?, num(&r.hi)?);
    Some((lo, if r.inclusive { hi } else { hi.saturating_sub(1) }))
}

/// 整数类型 `k` 上的范围限制 `in`：下限和上限（都含），都是 `k` 装得下的数。没有数满足时下限是最大的、上限是最小的。
pub(crate) fn int_bounds(r: &Refine, k: IntK) -> Option<(i128, i128)> {
    let ((lo, hi), (min, max)) = (bounds(r)?, int_range(k));
    Some(if lo > max || hi < min { (max, min) } else { (lo.max(min), hi.min(max)) })
}

/// 长度限制 `len`：下限和上限（都含），都是 `I64` 装得下的数。
pub(crate) fn len_bounds(r: &Refine) -> Option<(i128, i128)> {
    int_bounds(r, IntK::I64)
}

pub(crate) fn int_range(k: IntK) -> (i128, i128) {
    match k {
        IntK::I8 => (i8::MIN as i128, i8::MAX as i128),
        IntK::I16 => (i16::MIN as i128, i16::MAX as i128),
        IntK::I32 => (i32::MIN as i128, i32::MAX as i128),
        IntK::I64 => (i64::MIN as i128, i64::MAX as i128),
        IntK::U8 => (0, u8::MAX as i128),
        IntK::U16 => (0, u16::MAX as i128),
        IntK::U32 => (0, u32::MAX as i128),
        IntK::U64 => (0, u64::MAX as i128),
    }
}

// ------------------------------------------------------------ Schema

struct Gen<'t, 'c, 'w> {
    tys: &'t mut Types<'c, 'w>,
    /// 递归的类型：规范文本。它们放进 `$defs`，用到的地方写 `$ref`。
    defs: Vec<(String, Ty)>,
    /// 正在展开的自己定义的类型（规范文本）。
    stack: Vec<String>,
    /// 已经写进 `$defs` 的。
    done: Vec<(String, J)>,
}

impl<'c, 'w> Gen<'_, 'c, 'w> {
    /// 递归的类型放进顶层的 `$defs`。
    fn finish(&mut self, top: &mut J) {
        let mut k = 0;
        while k < self.defs.len() {
            let (name, ty) = self.defs[k].clone();
            self.stack = vec![name.clone()];
            let sch = self.adt(&ty);
            self.done.push((name, sch));
            k += 1;
        }
        if !self.done.is_empty() {
            set(top, "$defs", J::Obj(std::mem::take(&mut self.done)));
        }
    }

    /// `a` 是源码里写的类型（有的话），限制从它取，包括泛型参数上的（`List[String len 1..=2]`）。
    fn schema(&mut self, t: &Ty, a: Option<&Type>) -> J {
        let ty = |s: &str| ("type".to_string(), J::Str(s.into()));
        let r = a.and_then(refine_of);
        match t {
            Ty::Bool => J::Obj(vec![ty("boolean")]),
            Ty::Int(k) => {
                let (lo, hi) = r.filter(|r| r.kind == RefineKind::In).and_then(|r| int_bounds(r, *k)).unwrap_or(int_range(*k));
                J::Obj(vec![ty("integer"), ("minimum".into(), J::Num(lo.to_string())), ("maximum".into(), J::Num(hi.to_string()))])
            }
            Ty::Float(_) => {
                let mut o = vec![ty("number")];
                if let Some(r) = r.filter(|r| r.kind == RefineKind::In) {
                    o.push(("minimum".into(), J::Num(r.lo.replace('_', ""))));
                    o.push((if r.inclusive { "maximum" } else { "exclusiveMaximum" }.into(), J::Num(r.hi.replace('_', ""))));
                }
                J::Obj(o)
            }
            Ty::Char => J::Obj(vec![ty("string"), ("minLength".into(), J::Num("1".into())), ("maxLength".into(), J::Num("1".into()))]),
            Ty::Str => {
                let mut o = vec![ty("string")];
                if let Some((a, b)) = r.filter(|r| r.kind == RefineKind::Len).and_then(len_bounds) {
                    o.push(("minLength".into(), J::Num(a.to_string())));
                    o.push(("maxLength".into(), J::Num(b.to_string())));
                }
                J::Obj(o)
            }
            Ty::Bytes => {
                let mut o = vec![ty("string"), ("contentEncoding".into(), J::Str("base64".into()))];
                // 字节数 Schema 里表示不了，用 x- 开头的关键字给宿主看（agent.md 第 3 节）。
                if let Some((a, b)) = r.filter(|r| r.kind == RefineKind::Len).and_then(len_bounds) {
                    o.push(("x-minBytes".into(), J::Num(a.to_string())));
                    o.push(("x-maxBytes".into(), J::Num(b.to_string())));
                }
                J::Obj(o)
            }
            Ty::Duration => J::Obj(vec![ty("string"), ("pattern".into(), J::Str("^[0-9]+(ns|us|ms|s|min|h)$".into()))]),
            Ty::Tokens => J::Obj(vec![ty("integer"), ("minimum".into(), J::Num("0".into()))]),
            Ty::Unit | Ty::RangeErr | Ty::OverBudget => J::Obj(vec![ty("null")]),
            Ty::List(x) => {
                let mut o = vec![ty("array"), ("items".into(), self.schema(x, arg_of(a, "List", 0)))];
                if let Some((a, b)) = r.filter(|r| r.kind == RefineKind::Len).and_then(len_bounds) {
                    o.push(("minItems".into(), J::Num(a.to_string())));
                    o.push(("maxItems".into(), J::Num(b.to_string())));
                }
                J::Obj(o)
            }
            Ty::Map(k, v) if **k == Ty::Str => J::Obj(vec![ty("object"), ("additionalProperties".into(), self.schema(v, arg_of(a, "Map", 1)))]),
            Ty::Map(k, v) => {
                let pair = J::Arr(vec![self.schema(k, arg_of(a, "Map", 0)), self.schema(v, arg_of(a, "Map", 1))]);
                J::Obj(vec![
                    ty("array"),
                    (
                        "items".into(),
                        J::Obj(vec![
                            ty("array"),
                            ("prefixItems".into(), pair),
                            ("minItems".into(), J::Num("2".into())),
                            ("maxItems".into(), J::Num("2".into())),
                        ]),
                    ),
                ])
            }
            Ty::Opt(x) => J::Obj(vec![("anyOf".into(), J::Arr(vec![self.schema(x, arg_of(a, "Option", 0)), J::Obj(vec![ty("null")])]))]),
            Ty::Preview(x) => self.schema(x, arg_of(a, "Preview", 0)),
            Ty::Res(x, e) => {
                let (ax, ae) = (arg_of(a, "Result", 0), arg_of(a, "Result", 1));
                J::Obj(vec![("anyOf".into(), J::Arr(vec![self.one_key("ok", x, ax), self.one_key("err", e, ae)]))])
            }
            Ty::Union(_) => {
                let ms = self.tys.union_members(t);
                let items = ms.iter().map(|m| self.one_key(&self.tys.canon(m), m, None)).collect();
                J::Obj(vec![("anyOf".into(), J::Arr(items))])
            }
            Ty::Adt(..) => {
                let name = self.tys.canon(t);
                if self.stack.contains(&name) {
                    if !self.defs.iter().any(|(n, _)| *n == name) {
                        self.defs.push((name.clone(), t.clone()));
                    }
                    return J::Obj(vec![("$ref".into(), J::Str(format!("#/$defs/{name}")))]);
                }
                if self.defs.iter().any(|(n, _)| *n == name) {
                    return J::Obj(vec![("$ref".into(), J::Str(format!("#/$defs/{name}")))]);
                }
                self.stack.push(name);
                let s = self.adt(t);
                self.stack.pop();
                s
            }
            // X0409 已经排除了编码不了的类型。
            _ => J::Obj(Vec::new()),
        }
    }

    /// `{"键": 值}`：只有一个属性的对象。
    fn one_key(&mut self, key: &str, t: &Ty, a: Option<&Type>) -> J {
        let v = self.schema(t, a);
        J::Obj(vec![
            ("type".into(), J::Str("object".into())),
            ("properties".into(), J::Obj(vec![(key.to_string(), v)])),
            ("required".into(), J::Arr(vec![J::Str(key.to_string())])),
            ("additionalProperties".into(), J::Bool(false)),
        ])
    }

    /// 记录、选择、区分类型。
    fn adt(&mut self, t: &Ty) -> J {
        let Ty::Adt(id, args) = t else { return J::Obj(Vec::new()) };
        let (kind, doc, item) = self.decl(id);
        let mut s = match kind {
            Some(DefKind::Record) => {
                let fields = self.tys.q.record_fields(id, args);
                let ast_fields = match item {
                    Some(ItemKind::Record(r)) => Some(&r.fields),
                    _ => None,
                };
                let mut props = Vec::new();
                let mut required = Vec::new();
                for (k, (name, fty)) in fields.iter().enumerate() {
                    let af = ast_fields.and_then(|fs| fs.get(k));
                    let mut sch = self.schema(fty, af.map(|f| &f.ty));
                    if let Some(d) = af.and_then(|f| f.doc.as_ref()) {
                        set(&mut sch, "description", J::Str(split_doc(Some(d), &[]).0));
                    }
                    if !matches!(fty, Ty::Opt(_)) {
                        required.push(J::Str(name.clone()));
                    }
                    props.push((name.clone(), sch));
                }
                J::Obj(vec![
                    ("type".into(), J::Str("object".into())),
                    ("properties".into(), J::Obj(props)),
                    ("required".into(), J::Arr(required)),
                    ("additionalProperties".into(), J::Bool(false)),
                ])
            }
            Some(DefKind::Choice) => {
                let vs = self.tys.q.variants(id, args);
                let ast_vs = match item {
                    Some(ItemKind::Choice(c)) => Some(&c.variants),
                    _ => None,
                };
                let docs: Vec<Option<String>> = (0..vs.len())
                    .map(|k| ast_vs.and_then(|v| v.get(k)).and_then(|v| v.doc.as_ref()).map(|d| split_doc(Some(d), &[]).0))
                    .collect();
                if vs.iter().all(|(_, f)| f.is_none()) && docs.iter().all(|d| d.is_none()) {
                    J::Obj(vec![("type".into(), J::Str("string".into())), ("enum".into(), J::Arr(vs.iter().map(|(n, _)| J::Str(n.clone())).collect()))])
                } else {
                    let mut items = Vec::new();
                    for (k, (name, fields)) in vs.iter().enumerate() {
                        let mut one = match fields {
                            None => J::Obj(vec![("const".into(), J::Str(name.clone()))]),
                            Some(fs) => {
                                let ast_fs = ast_vs.and_then(|v| v.get(k)).and_then(|v| v.fields.as_ref());
                                let mut props = Vec::new();
                                let mut required = Vec::new();
                                for (j, (fname, fty)) in fs.iter().enumerate() {
                                    let af = ast_fs.and_then(|p| p.get(j)).map(|p| &p.ty);
                                    props.push((fname.clone(), self.schema(fty, af)));
                                    if !matches!(fty, Ty::Opt(_)) {
                                        required.push(J::Str(fname.clone()));
                                    }
                                }
                                let body = J::Obj(vec![
                                    ("type".into(), J::Str("object".into())),
                                    ("properties".into(), J::Obj(props)),
                                    ("required".into(), J::Arr(required)),
                                    ("additionalProperties".into(), J::Bool(false)),
                                ]);
                                J::Obj(vec![
                                    ("type".into(), J::Str("object".into())),
                                    ("properties".into(), J::Obj(vec![(name.clone(), body)])),
                                    ("required".into(), J::Arr(vec![J::Str(name.clone())])),
                                    ("additionalProperties".into(), J::Bool(false)),
                                ])
                            }
                        };
                        if let Some(d) = &docs[k] {
                            set(&mut one, "description", J::Str(d.clone()));
                        }
                        items.push(one);
                    }
                    J::Obj(vec![("anyOf".into(), J::Arr(items))])
                }
            }
            Some(DefKind::Distinct) => {
                let base = self.tys.q.distinct_base(id);
                // 底层类型上的限制（`distinct Pct = U8 in 0..=100`）也写进去。
                let ast = match item {
                    Some(ItemKind::Distinct(d)) => Some(&d.ty),
                    _ => None,
                };
                self.schema(&base, ast)
            }
            _ => J::Obj(Vec::new()),
        };
        if let Some(d) = doc {
            if !d.is_empty() && get(&s, "description").is_none() {
                set(&mut s, "description", J::Str(d));
            }
        }
        s
    }

    /// 自己定义的类型的种类、文档注释和语法树。
    fn decl(&self, id: &TypeId) -> (Option<DefKind>, Option<String>, Option<&'w ItemKind>) {
        let Some(d) = self.tys.q.def(id.m, &id.name) else { return (None, None, None) };
        let w = self.tys.q.world();
        let doc = w.files[d.file].ast.as_ref().and_then(|a| a.items.get(d.item)).and_then(|i| i.doc.as_ref()).map(|x| split_doc(Some(x), &[]).0);
        (Some(d.kind), doc, Some(self.tys.q.item(&d)))
    }
}

// ------------------------------------------------------------ JSON

/// 生成用的 JSON 值；对象保持插入的顺序。
#[derive(Debug, Clone)]
enum J {
    Bool(bool),
    /// 已经写好的数字文本。
    Num(String),
    Str(String),
    Arr(Vec<J>),
    Obj(Vec<(String, J)>),
}

fn set(o: &mut J, key: &str, v: J) {
    if let J::Obj(kv) = o {
        match kv.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = v,
            None => kv.push((key.to_string(), v)),
        }
    }
}

fn get<'a>(o: &'a J, key: &str) -> Option<&'a J> {
    match o {
        J::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

impl J {
    /// 缩进两格的 JSON；只有标量的短数组、对象写在一行。
    fn print(&self, ind: usize) -> String {
        match self {
            J::Bool(b) => b.to_string(),
            J::Num(n) => n.clone(),
            J::Str(s) => json_str(s),
            J::Arr(xs) if xs.is_empty() => "[]".into(),
            J::Obj(kv) if kv.is_empty() => "{}".into(),
            J::Arr(xs) if xs.iter().all(|x| x.scalar()) => format!("[{}]", xs.iter().map(|x| x.print(0)).collect::<Vec<_>>().join(", ")),
            J::Arr(xs) => {
                let pad = "  ".repeat(ind + 1);
                let body: Vec<String> = xs.iter().map(|x| format!("{pad}{}", x.print(ind + 1))).collect();
                format!("[\n{}\n{}]", body.join(",\n"), "  ".repeat(ind))
            }
            J::Obj(kv) if kv.len() <= 3 && kv.iter().all(|(_, v)| v.scalar()) => {
                format!("{{{}}}", kv.iter().map(|(k, v)| format!("{}: {}", json_str(k), v.print(0))).collect::<Vec<_>>().join(", "))
            }
            J::Obj(kv) => {
                let pad = "  ".repeat(ind + 1);
                let body: Vec<String> = kv.iter().map(|(k, v)| format!("{pad}{}: {}", json_str(k), v.print(ind + 1))).collect();
                format!("{{\n{}\n{}}}", body.join(",\n"), "  ".repeat(ind))
            }
        }
    }

    fn scalar(&self) -> bool {
        matches!(self, J::Bool(_) | J::Num(_) | J::Str(_)) || matches!(self, J::Arr(x) if x.is_empty()) || matches!(self, J::Obj(x) if x.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 限制里的数再大，得到的两端也是类型装得下的；没有数满足时，下限比上限大。
    #[test]
    fn bounds_fit_the_type() {
        let r = |kind, lo: &str, hi: &str, inclusive| Refine { kind, lo: lo.into(), hi: hi.into(), inclusive };
        let within = |k, lo, hi, inclusive| int_bounds(&r(RefineKind::In, lo, hi, inclusive), k);
        assert_eq!(within(IntK::U8, "1", "0x80", true), Some((1, 128)));
        assert_eq!(within(IntK::U8, "-5", "1_000", false), Some((0, 255)));
        assert_eq!(within(IntK::U8, "300", "400", true), Some((255, 0)));
        assert_eq!(within(IntK::U8, "0", "0", false), Some((255, 0)));
        assert_eq!(within(IntK::I64, "5", "1", true), Some((5, 1)));
        assert_eq!(within(IntK::I64, "9223372036854775808", "9223372036854775809", true), Some((i64::MAX.into(), i64::MIN.into())));
        let (huge, low) = ("9".repeat(60), format!("-{}", "9".repeat(60)));
        assert_eq!(within(IntK::I64, &low, &huge, false), Some(int_range(IntK::I64)));
        assert_eq!(within(IntK::I64, "1.5", "2.5", true), None);
        assert_eq!(len_bounds(&r(RefineKind::Len, "1", &huge, true)), Some((1, i64::MAX.into())));
    }
}
