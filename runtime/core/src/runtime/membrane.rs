//! 端口名只在一根线内有效。占用和复原按实际共享区和字节范围计算。
use crate::{Access, Field, Plan};
use std::{
    ops::Range,
    sync::{Arc, Mutex, Weak},
};
use x_execution::FieldStorage;
use x_membrane::Segment;
use x_xir::{xtype::Layouts, TypeDecl, TypeKind};

struct Storage {
    segment: Arc<Segment>,
    offset: usize,
}
impl FieldStorage for Storage {
    fn read(&self, dst: &mut [u8]) -> Result<(), String> {
        self.segment.read(self.offset, dst)
    }
    fn replace(&self, src: &[u8], expected: Option<&[u8]>) -> Result<Vec<u8>, String> {
        self.segment.replace(self.offset, src, expected)
    }
}

pub(crate) struct Binding {
    source: String,
    range: Range<usize>,
    ty: String,
    writer: bool,
    field: Field,
    segment: Arc<Segment>,
}

impl Binding {
    pub(crate) fn check(&self, other: &Binding, name: &str, holder: &str) -> Result<(), String> {
        if self.source != other.source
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
                "X0820：{name} 要改 {} {:?}，但它已被 {holder} 占用",
                self.source, self.range
            ));
        }
        if !same {
            return Err(format!("共享区 {} 的重叠字段布局不一致", self.source));
        }
        Ok(())
    }
}

/// 最后一个计划（含换线回滚用的旧计划）释放后，不再持有映射和字段层栈。
#[derive(Default)]
pub(super) struct Registry(Mutex<Vec<Weak<Binding>>>);

pub(super) struct Declaration<'a> {
    pub key: &'a str,
    pub source: &'a str,
    pub offset: usize,
    pub ty: &'a str,
    pub flags: u32,
}

// 只收集值内部的 Bool，读时规范化副本，撤销时仍使用原始字节。
fn collect(
    types: &[TypeDecl],
    ty: &str,
    base: usize,
    bools: &mut Vec<usize>,
) -> Result<(), String> {
    match ty {
        "Bool" => bools.push(base),
        "I8" | "I16" | "I32" | "I64" | "U8" | "U16" | "U32" | "U64" | "F32" | "F64" => {}
        _ => match types.iter().find(|t| t.name == ty).map(|t| &t.kind) {
            Some(TypeKind::Distinct { base: inner }) => collect(types, inner, base, bools)?,
            Some(TypeKind::Record { fields, .. }) => {
                for f in fields {
                    collect(
                        types,
                        &f.ty,
                        base.checked_add(f.offset as usize)
                            .ok_or("膜记录偏移溢出")?,
                        bools,
                    )?
                }
            }
            _ => return Err(format!("无效的膜字段类型 {ty}")),
        },
    }
    Ok(())
}

impl Registry {
    pub(super) fn bind(
        &self,
        p: &mut Plan,
        types: &[TypeDecl],
        d: Declaration<'_>,
    ) -> Result<Vec<usize>, String> {
        let Declaration {
            key,
            source,
            offset,
            ty,
            flags,
        } = d;
        let layout = Layouts::new(types)
            .of_text(ty)
            .map_err(|_| format!("未知的膜字段布局 {ty}"))?;
        let width = layout.size as usize;
        if !offset.is_multiple_of(layout.align as usize) {
            return Err(format!("膜字段 {key} 的大小或对齐无效"));
        }
        let end = offset.checked_add(width).ok_or("膜字段偏移溢出")?;
        let writer = flags & 4 != 0;
        let access = if flags & 2 != 0 {
            Access::Layered
        } else {
            Access::Exclusive
        };
        let mut bools = vec![];
        collect(types, ty, 0, &mut bools)?;
        if bools.iter().any(|&i| i >= width) {
            return Err("膜记录的 Bool 偏移越界".into());
        }
        // 显式 Plan 继续支持宿主提供的进程内字段。
        if let Some(f) = p.fields.iter().chain(&p.inputs).find(|f| f.name() == key) {
            if f.width() != width
                || (writer && (!p.fields.iter().any(|g| g.name() == key) || f.access() != access))
            {
                return Err(format!("膜字段 {key} 的布局或占用不符"));
            }
            return Ok(bools);
        }
        let source = x_membrane::canonical_name(source)?;
        let mut registry = self.0.lock().unwrap();
        registry.retain(|b| b.strong_count() > 0);
        let mut segment = None;
        let mut existing = None;
        for b in registry.iter().filter_map(Weak::upgrade) {
            if b.source == source && b.writer == writer {
                segment = Some(b.segment.clone());
                if b.range == (offset..end) && b.ty == ty && b.field.access() == access {
                    existing = Some(b);
                    break;
                }
            }
        }
        let binding = if let Some(b) = existing {
            b
        } else {
            let segment = match segment {
                Some(s) => s,
                None => Arc::new(Segment::open(&source, writer)?),
            };
            segment
                .check_range(offset, width)
                .map_err(|e| format!("膜字段 {key}，{e}"))?;
            let storage = Arc::new(Storage {
                segment: segment.clone(),
                offset,
            });
            let field = Field::backed(key, access, width, storage);
            let b = Arc::new(Binding {
                source,
                range: offset..end,
                ty: ty.into(),
                writer,
                field,
                segment,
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
