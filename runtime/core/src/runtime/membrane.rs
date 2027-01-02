//! 端口名只在一根线内有效。占用和复原按实际共享区和字节范围计算。
use crate::wake::Wakeups;
use crate::{Access, Field, Plan, StrandId};
use std::{
    ops::Range,
    sync::{Arc, Mutex, Weak},
};
use x_execution::{FieldStorage, Watchers};
use x_xir::{xtype::{self, Layouts}, TypeKind};
mod source;
pub(crate) use source::{Source, HOST};

struct Storage {
    source: Arc<Source>,
    offset: usize,
}
impl FieldStorage for Storage {
    // 别的程序写到一半时崩溃，系统只对下一次加锁报一次错。标量不会撕裂，
    // 创建者离开也另有处理，所以再试一次，不让线跟着出故障。
    fn read(&self, dst: &mut [u8]) -> Result<(), String> {
        let segment = self.source.segment()?;
        segment
            .read(self.offset, dst)
            .or_else(|_| segment.read(self.offset, dst))
    }
    fn replace(&self, src: &[u8], expected: Option<&[u8]>) -> Result<Vec<u8>, String> {
        let segment = self.source.segment()?;
        segment
            .replace(self.offset, src, expected)
            .or_else(|_| segment.replace(self.offset, src, expected))
    }
    fn watchers(&self) -> Option<&Watchers> {
        Some(self.source.watchers())
    }
}

/// 线对一块膜的依赖。
#[derive(Clone)]
pub(crate) struct Port {
    pub(crate) key: String,
    pub(crate) optional: bool,
    /// 字段都由宿主直接提供时为空，算作一直都在。
    pub(crate) source: Option<Arc<Source>>,
    /// 字段名和它在共享区里的范围。
    pub(crate) fields: Vec<(String, Range<usize>)>,
}
impl Port {
    /// 还没有出现时，告诉用户在等什么。
    pub(crate) fn missing(&self) -> Option<String> {
        let source = self.source.as_ref()?;
        (!self.optional && source.present().is_none())
            .then(|| format!("{} (shared region {})", self.key, source.name()))
    }
    /// 共享区的名字。由宿主直接提供时为空。
    pub(crate) fn shared(&self) -> Option<&str> {
        self.source.as_ref().map(|s| s.name())
    }
    pub(crate) fn present(&self) -> Option<StrandId> {
        match &self.source {
            Some(s) => s.present(),
            None => Some(HOST),
        }
    }
    /// 每次出现都要检查，创建者可能换了一个容量。
    pub(crate) fn check(&self) -> Result<(), String> {
        let Some(source) = &self.source else {
            return Ok(());
        };
        let segment = source.segment()?;
        for (name, range) in &self.fields {
            segment
                .check_range(range.start, range.len())
                .map_err(|e| format!("membrane field {name}: {e}"))?
        }
        Ok(())
    }
}

pub(crate) struct Binding {
    source: Arc<Source>,
    range: Range<usize>,
    ty: String,
    writer: bool,
    field: Field,
}

impl Binding {
    pub(super) fn source(&self) -> &Arc<Source> {
        &self.source
    }
    pub(super) fn writes(&self) -> bool {
        self.writer
    }
    pub(super) fn range(&self) -> Range<usize> {
        self.range.clone()
    }
    pub(crate) fn check(&self, other: &Binding, name: &str, holder: &str) -> Result<(), String> {
        if self.source.name() != other.source.name()
            || self.range.end <= other.range.start
            || other.range.end <= self.range.start
        {
            return Ok(());
        }
        let same = self.range == other.range && self.ty == other.ty;
        if self.writer
            && other.writer
            && !(same
                && self.field.access() == Access::Layered
                && self.field.same_location(&other.field))
        {
            return Err(format!(
                "X0820: {name} wants to change {} {:?}, but {holder} already holds it",
                self.source.name(),
                self.range
            ));
        }
        if !same {
            return Err(format!(
                "overlapping fields in shared region {} have different layouts",
                self.source.name()
            ));
        }
        Ok(())
    }
}

/// 最后一个计划（含换线回滚用的旧计划）释放后，不再持有映射和字段层栈。
pub(super) struct Registry {
    wakeups: Arc<Wakeups>,
    bindings: Mutex<Vec<Weak<Binding>>>,
    sources: Mutex<Vec<Weak<Source>>>,
}

pub(super) struct Declaration<'a> {
    pub key: &'a str,
    pub source: &'a str,
    pub offset: usize,
    pub ty: &'a str,
    pub flags: u32,
}

// 只收集值内部的 Bool，读时规范化副本，撤销时仍使用原始字节。
fn collect(
    layouts: &mut Layouts<'_>,
    ty: &str,
    base: usize,
    bools: &mut Vec<usize>,
) -> Result<(), String> {
    let invalid = || format!("invalid membrane field type {ty}");
    let t = xtype::parse(ty).map_err(|_| invalid())?;
    if layouts.part(&t).map_err(|_| invalid())?.1 {
        return Err(invalid());
    }
    match ty {
        "Bool" => bools.push(base),
        "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" | "F32" | "F64" => {}
        _ => match layouts.decl(ty).map(|t| &t.kind) {
            Some(TypeKind::Distinct { base: inner }) => collect(layouts, inner, base, bools)?,
            Some(TypeKind::Record { fields, .. }) => {
                for f in fields {
                    collect(
                        layouts,
                        &f.ty,
                        base.checked_add(f.offset as usize)
                            .ok_or("membrane record offset overflow")?,
                        bools,
                    )?
                }
            }
            _ => return Err(invalid()),
        },
    }
    Ok(())
}

impl Registry {
    pub(super) fn new(wakeups: Arc<Wakeups>) -> Self {
        Self {
            wakeups,
            bindings: Default::default(),
            sources: Default::default(),
        }
    }
    pub(super) fn wakeups(&self) -> &Arc<Wakeups> {
        &self.wakeups
    }
    /// 同一块共享区只打开一次，由所有字段共用。
    pub(super) fn source(&self, name: &str) -> Result<Arc<Source>, String> {
        let name = x_membrane::canonical_name(name)?;
        let mut all = self.sources.lock().unwrap();
        all.retain(|s| s.strong_count() > 0);
        if let Some(s) = all
            .iter()
            .filter_map(Weak::upgrade)
            .find(|s| s.name() == name)
        {
            return Ok(s);
        }
        let source = Arc::new(Source::new(name, self.wakeups.clone())?);
        all.push(Arc::downgrade(&source));
        Ok(source)
    }
    /// 关掉创建者已经离开、也没有线在用的共享区，返回新发现的打开失败。
    pub(super) fn sweep(&self, used: impl Fn(StrandId) -> bool) -> Vec<String> {
        let all: Vec<_> = {
            let all = self.sources.lock().unwrap();
            all.iter().filter_map(Weak::upgrade).collect()
        };
        for s in &all {
            s.release(&used)
        }
        all.iter().filter_map(|s| s.problem()).collect()
    }

    pub(super) fn bind(
        &self,
        p: &mut Plan,
        mut layouts: Layouts<'_>,
        d: Declaration<'_>,
    ) -> Result<Vec<usize>, String> {
        let Declaration {
            key,
            source,
            offset,
            ty,
            flags,
        } = d;
        let layout = layouts
            .of_text(ty)
            .map_err(|_| format!("unknown layout of membrane field type {ty}"))?;
        let width = layout.size as usize;
        if !offset.is_multiple_of(layout.align as usize) {
            return Err(format!("invalid size or alignment of membrane field {key}"));
        }
        let end = offset
            .checked_add(width)
            .ok_or("membrane field offset overflow")?;
        let writer = flags & 4 != 0;
        let access = if flags & 2 != 0 {
            Access::Layered
        } else {
            Access::Exclusive
        };
        let mut bools = vec![];
        collect(&mut layouts, ty, 0, &mut bools)?;
        if bools.iter().any(|&i| i >= width) {
            return Err("a Bool in a membrane record is out of bounds".into());
        }
        // 显式 Plan 继续支持宿主提供的进程内字段。
        if let Some(f) = p.fields.iter().chain(&p.inputs).find(|f| f.name() == key) {
            if f.width() != width
                || (writer && (!p.fields.iter().any(|g| g.name() == key) || f.access() != access))
            {
                return Err(format!(
                    "the layout or access of membrane field {key} does not match"
                ));
            }
            return Ok(bools);
        }
        let source = self.source(source)?;
        let mut registry = self.bindings.lock().unwrap();
        registry.retain(|b| b.strong_count() > 0);
        let existing = registry.iter().filter_map(Weak::upgrade).find(|b| {
            Arc::ptr_eq(&b.source, &source)
                && b.writer == writer
                && b.range == (offset..end)
                && b.ty == ty
                && b.field.access() == access
        });
        let binding = if let Some(b) = existing {
            b
        } else {
            let storage = Arc::new(Storage {
                source: source.clone(),
                offset,
            });
            let field = Field::backed(key, access, width, storage);
            let b = Arc::new(Binding {
                source,
                range: offset..end,
                ty: ty.into(),
                writer,
                field,
            });
            registry.push(Arc::downgrade(&b));
            b
        };
        let fields = if writer { &mut p.fields } else { &mut p.inputs };
        fields.push(binding.field.alias(key));
        p.shared.insert(key.to_owned(), binding);
        Ok(bools)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use x_xir::{FieldLayout, TypeDecl, TypeTable};

    #[test]
    fn membrane_rejects_recursive_fields() {
        let record = |name: &str, ty: &str| TypeDecl {
            name: name.into(), pos: Default::default(),
            kind: TypeKind::Record { size: 8, align: 8, fields: vec![
                FieldLayout { name: "x".into(), ty: ty.into(), offset: 0 },
            ] },
        };
        let table = TypeTable::new(vec![
            record("R", "R"), record("A", "B"), record("B", "A"),
            TypeDecl { name: "Link".into(), pos: Default::default(),
                kind: TypeKind::Distinct { base: "R".into() } },
            record("Count", "I64"), record("Flag", "Bool"),
        ]);
        let mut layouts = table.layouts();
        let mut flags = vec![];
        for t in ["R", "A", "B", "Link"] {
            assert_eq!(collect(&mut layouts, t, 0, &mut flags),
                       Err(format!("invalid membrane field type {t}")));
        }
        collect(&mut layouts, "Count", 0, &mut flags).unwrap();
        collect(&mut layouts, "Flag", 8, &mut flags).unwrap();
        assert_eq!(flags, [8]);
    }
}
