//! 受信目标只生成可检查的操作序列，不加载本机库或授予权限。
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;
use x_syntax::ast::*;
use x_xir::c_layout::{self, Layout, Target};
mod body;

const BARE: &str = "x86_64-unknown-none";

#[derive(Clone, Copy)]
enum Profile {
    Hosted(Target),
    Bare { caller: bool },
}

impl Profile {
    fn triple(self) -> &'static str {
        match self {
            Self::Hosted(t) => t.triple(),
            Self::Bare { .. } => BARE,
        }
    }

    fn bare(self) -> bool {
        matches!(self, Self::Bare { .. })
    }

    // 白名单只覆盖无需运行库的操作。新增加的宿主操作默认拒绝。
    fn allows(self, op: &str, args: &[String]) -> bool {
        let Self::Bare { caller } = self else {
            return true;
        };
        match op {
            "copy" | "add" | "sub" | "mul" | "size_of" | "align_of" => true,
            "allocate" => caller && args.first().is_some_and(|v| v == "caller_heap"),
            "transfer" | "drop" | "borrow" | "borrow_mut" | "release" | "store" | "load" => caller,
            _ => false,
        }
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let [path, flag, triple, options @ ..] = args else {
        return usage();
    };
    if flag != "--target" || path.starts_with('-') {
        return usage();
    }
    let target = match (triple.as_str(), options) {
        (BARE, []) => Profile::Bare { caller: false },
        (BARE, [flag, provider]) if flag == "--allocator" && provider == "caller" => {
            Profile::Bare { caller: true }
        }
        (_, []) => match triple.parse::<Target>() {
            Ok(t) => Profile::Hosted(t),
            Err(_) => return usage(),
        },
        _ => return usage(),
    };
    let src = match crate::read(Path::new(path)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let parsed = x_syntax::parse_source(&src);
    if let Some(d) = parsed.diags.first() {
        eprintln!("{path}:{}:{}: {} {}", d.line, d.col, d.code, d.message);
        return ExitCode::FAILURE;
    }
    let Some(file) = parsed.file else {
        return ExitCode::FAILURE;
    };
    match lower(&file, target) {
        Ok(ir) => {
            println!("{ir}");
            ExitCode::SUCCESS
        }
        Err((pos, e)) => {
            eprintln!("{path}:{}:{}: 系统目标 {e}", pos.line, pos.col);
            ExitCode::FAILURE
        }
    }
}
fn usage() -> ExitCode {
    eprintln!("用法：x native <文件.x> --target <x86_64-pc-windows-msvc|x86_64-unknown-linux-gnu|x86_64-unknown-none> [--allocator caller]");
    ExitCode::from(2)
}
type Checked<T> = Result<T, (Pos, String)>;
fn simple(t: &Type) -> Checked<&str> {
    if let [part] = t.terms.as_slice() {
        if let [name] = part.path.as_slice() {
            if !part.view && part.args.is_empty() && part.refine.is_none() && part.version.is_none()
            {
                return Ok(&name.name);
            }
        }
    }
    Err((t.pos, "只支持具体值类型".into()))
}
fn scalar(target: Profile, name: &str) -> Option<Layout> {
    let c = match name {
        "I8" => "int8_t",
        "U8" => "uint8_t",
        "I16" => "int16_t",
        "U16" => "uint16_t",
        "I32" => "int32_t",
        "U32" => "uint32_t",
        "I64" => "int64_t",
        "U64" => "uint64_t",
        "F32" => "float",
        "F64" => "double",
        "CLong" => "long",
        _ => return None,
    };
    match target {
        Profile::Hosted(t) => t.scalar(c).map(|x| x.0),
        Profile::Bare { .. } => {
            let size = match name {
                "I8" | "U8" => 1,
                "I16" | "U16" => 2,
                "I32" | "U32" => 4,
                "I64" | "U64" => 8,
                _ => return None,
            };
            Some(Layout { size, align: size })
        }
    }
}
fn lower(file: &File, target: Profile) -> Checked<Value> {
    if let Some(u) = file.uses.first() {
        return Err((u.pos, "此目标不导入普通包".into()));
    }
    let mut names = BTreeSet::new();
    let mut records = BTreeMap::new();
    let mut layouts = vec![];
    let mut workers = BTreeMap::new();
    let mut functions = vec![];
    for item in &file.items {
        let err = |s: &str| (item.pos, s.to_owned());
        let name = match &item.kind {
            ItemKind::Record(r) => &r.name.name,
            ItemKind::Fn(f) => &f.sig.name.name,
            _ => return Err(err("只接受 record 和 fn")),
        };
        if matches!(
            name.as_str(),
            "F32" | "F64" | "CLong" | "SharedAtomic" | "SharedMutex"
        ) || scalar(target, name).is_some()
            || !names.insert(name)
            || !name.is_ascii()
        {
            return Err(err("顶层名字必须唯一，限 ASCII 且不得覆盖标量"));
        }
        match &item.kind {
            ItemKind::Record(r) => {
                if !r.generics.is_empty() || r.version.is_some() || r.fields.is_empty() {
                    return Err(err("需要非空、无版本和泛型的结构"));
                }
                let mut seen = BTreeSet::new();
                let mut fields = vec![];
                let mut sizes = vec![];
                for field in &r.fields {
                    if !seen.insert(&field.name.name) {
                        return Err((field.name.pos, "重复字段".into()));
                    }
                    let ty = simple(&field.ty)?;
                    let layout = scalar(target, ty)
                        .or_else(|| records.get(ty).copied())
                        .ok_or((field.ty.pos, "需要标量或已定义的结构".into()))?;
                    sizes.push(layout);
                    fields.push(json!({"name":field.name.name,"type":ty}));
                }
                let (size, offsets) = c_layout::record(&sizes).map_err(err)?;
                for (f, n) in fields.iter_mut().zip(offsets) {
                    f["offset"] = json!(n)
                }
                layouts
                    .push(json!({"name":name,"fields":fields,"size":size.size,"align":size.align}));
                records.insert(name.clone(), size);
            }
            ItemKind::Fn(f) => {
                if f.owner.is_some()
                    || f.native
                    || !f.sig.generics.is_empty()
                    || !f.sig.uses.is_empty()
                    || f.sig.ret.as_ref().map(simple).transpose()? != Some("I64")
                    || f.sig.params.len() > 8
                {
                    return Err(err("只接受至多八个 I64 参数、返回 I64 的普通函数"));
                }
                let mut shared = None;
                for (i, p) in f.sig.params.iter().enumerate() {
                    match simple(&p.ty)? {
                        "I64" => {}
                        ty @ ("SharedAtomic" | "SharedMutex")
                            if !item.public && i == 1 && f.sig.params.len() == 2 =>
                        {
                            shared = Some(ty)
                        }
                        _ => {
                            return Err((
                                p.ty.pos,
                                "公开参数只接受 I64，私有工作函数可额外借用同步对象".into(),
                            ))
                        }
                    }
                }
                if name == "entry" && (!item.public || !f.sig.params.is_empty()) {
                    return Err(err("入口必须为 pub fn entry() -> I64"));
                }
                if target.bare() && name != "entry" {
                    return Err(err("无宿主首版只接受 entry 函数"));
                }
                let ops = body::check(f, &records, &workers, shared, target)?;
                if !item.public && (f.sig.params.len() == 1 || shared.is_some()) {
                    workers.insert(name.clone(), shared);
                }
                functions.push(json!({"name":name,"export":item.public,"shared":shared,"params":f.sig.params.iter().map(|p|&p.name.name).collect::<Vec<_>>(),"ops":ops}));
            }
            _ => unreachable!(),
        }
    }
    if !file
        .items
        .iter()
        .any(|i| i.public && matches!(i.kind, ItemKind::Fn(_)))
    {
        return Err((Pos { line: 1, col: 1 }, "缺少公开函数".into()));
    }
    let mut ir = json!({"format":"x-native-1","target":target.triple(),"unwind":"forbidden","records":layouts,"functions":functions});
    if let Profile::Bare { caller } = target {
        ir["boot"] = json!({"entry":"entry","stack_align":16,"red_zone":false,"allocator":if caller {"caller"}else{"none"},"host":false});
    }
    Ok(ir)
}
