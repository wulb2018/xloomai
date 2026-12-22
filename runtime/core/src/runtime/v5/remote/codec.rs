//! remote.md 4–6。为本端的类型表准备布局，下标可表示 List 间接递归。
use super::super::{copy_out, guard, Heap};
use std::collections::{HashMap, HashSet};
use x_xir::{
    wire::{Decl, MAX_BYTES, MAX_DEPTH, MAX_MEMORY},
    xtype::{self, Layout, Layouts, XType},
    FieldLayout, TypeKind,
};

type Res<T> = Result<T, String>;
type Fields = Vec<(usize, usize)>; // (槽偏移，类型编号)
enum Kind {
    Scalar,
    Bool,
    Char,
    Bytes(bool),
    Sequence(usize, Fields),
    Tagged {
        short: bool,
        offset: usize,
        arms: Vec<Option<usize>>,
    },
    Record(Fields),
    Choice(Vec<Fields>),
    Alias(usize),
}
struct Node {
    size: usize,
    kind: Kind,
}
struct Builder<'a> {
    decl: &'a Decl,
    layouts: Layouts<'a>,
    index: HashMap<String, usize>,
    nodes: Vec<Node>,
}
impl Builder<'_> {
    fn fields(&mut self, fs: &[FieldLayout]) -> Res<Fields> {
        fs.iter()
            .map(|f| Ok((f.offset as usize, self.id(&xtype::parse(&f.ty)?)?)))
            .collect()
    }
    fn tuple(&mut self, ts: &[XType]) -> Res<Slot> {
        let ls = self.layouts(ts)?;
        let (offsets, layout) = xtype::record(&ls);
        let fields = ts
            .iter()
            .zip(offsets)
            .map(|(t, o)| Ok((o as usize, self.id(t)?)))
            .collect::<Res<_>>()?;
        Ok(Slot {
            size: layout.size as usize,
            fields,
        })
    }
    fn layouts(&mut self, ts: &[XType]) -> Res<Vec<Layout>> {
        ts.iter()
            .map(|t| self.layouts.of(t).map_err(|e| e.to_string()))
            .collect()
    }
    fn id(&mut self, t: &XType) -> Res<usize> {
        let name = t.to_string();
        if let Some(&id) = self.index.get(&name) {
            return Ok(id);
        }
        let id = self.nodes.len();
        let size = self.layouts.of(t).map_err(|e| e.to_string())?.size as usize;
        self.index.insert(name.clone(), id);
        self.nodes.push(Node {
            size,
            kind: Kind::Scalar,
        });
        let (k, args) = match t {
            XType::Named { name, args } => (name.as_str(), args),
            XType::Union(a) => ("|", a),
        };
        self.nodes[id].kind = match k {
            "Bool" => Kind::Bool,
            "Char" => Kind::Char,
            "String" | "Bytes" => Kind::Bytes(k == "String"),
            "List" | "Map" => {
                let row = self.tuple(args)?;
                Kind::Sequence(row.size, row.fields)
            }
            "Option" | "Result" | "|" => {
                let offset = xtype::tagged(&self.layouts(args)?).0 as usize;
                let mut arms = Vec::new();
                if k == "Option" {
                    arms.push(None);
                }
                for a in args {
                    arms.push(Some(self.id(a)?));
                }
                Kind::Tagged {
                    short: k != "|",
                    offset,
                    arms,
                }
            }
            "Preview" => return Err("远程调用不支持 Preview".into()),
            _ if xtype::is_builtin(k) => Kind::Scalar,
            _ => match &self
                .decl
                .types
                .iter()
                .find(|d| d.name == name)
                .ok_or("远程类型表不完整")?
                .kind
            {
                TypeKind::Distinct { base } => Kind::Alias(self.id(&xtype::parse(base)?)?),
                TypeKind::Record { fields, .. } => Kind::Record(self.fields(fields)?),
                TypeKind::Choice { variants, .. } => Kind::Choice(
                    variants
                        .iter()
                        .map(|v| self.fields(&v.fields))
                        .collect::<Res<_>>()?,
                ),
            },
        };
        Ok(id)
    }
}

pub(in crate::runtime::v5) struct Slot {
    pub size: usize,
    fields: Fields,
}
pub(in crate::runtime::v5) struct Codec {
    nodes: Vec<Node>,
    pub calls: Vec<(Slot, Slot)>,
}
impl Codec {
    pub fn new(decl: &Decl) -> Res<Self> {
        let mut b = Builder {
            decl,
            layouts: Layouts::new(&decl.types),
            index: HashMap::new(),
            nodes: vec![],
        };
        let mut calls = vec![];
        for m in &decl.iface.members {
            let args = m
                .params
                .iter()
                .map(|(_, t)| xtype::parse(t))
                .collect::<Res<Vec<_>>>()?;
            let args = b.tuple(&args)?;
            let ret = b.tuple(&[xtype::parse(&m.ret)?])?;
            if args.size > MAX_MEMORY || ret.size > MAX_MEMORY {
                return Err("远程调用槽过大".into());
            }
            calls.push((args, ret));
        }
        Ok(Self {
            nodes: b.nodes,
            calls,
        })
    }
    pub fn encode(&self, slot: &Slot, mut mem: Vec<u8>) -> Res<Vec<u8>> {
        let mut io = Stream::encoder();
        self.fields(&slot.fields, &mut mem, &mut io, 0, false)?;
        Ok(io.data)
    }
    pub fn decode(&self, slot: &Slot, data: Vec<u8>, heap: &Heap) -> Res<Vec<u8>> {
        if data.len() > MAX_BYTES {
            return Err("RPC 值超过 16 MiB".into());
        }
        let mut mem = vec![0; slot.size];
        let mut io = Stream {
            end: data.len(),
            data,
            pos: 0,
            heap: Some(heap),
            left: MAX_MEMORY,
        };
        self.fields(&slot.fields, &mut mem, &mut io, 0, false)?;
        if io.pos != io.end {
            return Err("RPC 值有多余字节".into());
        }
        Ok(mem)
    }
    fn fields(
        &self,
        fields: &Fields,
        mem: &mut [u8],
        io: &mut Stream,
        depth: usize,
        window: bool,
    ) -> Res<()> {
        for &(off, id) in fields {
            if window
                && io.heap.is_some()
                && io.pos == io.end
                && matches!(&self.nodes[id].kind,Kind::Tagged{arms,..} if arms.first()==Some(&None))
            {
                continue; // 新版末尾缺失的 Option 保持全零。
            }
            self.value(id, mem.get_mut(off..).ok_or("RPC 字段偏移越界")?, io, depth)?;
        }
        Ok(())
    }
    fn value(&self, mut id: usize, mem: &mut [u8], io: &mut Stream, depth: usize) -> Res<()> {
        while let Kind::Alias(next) = self.nodes[id].kind {
            id = next
        }
        let node = &self.nodes[id];
        let mem = mem.get_mut(..node.size).ok_or("RPC 槽太小")?;
        let d = depth + 1;
        if d > MAX_DEPTH
            && matches!(
                node.kind,
                Kind::Tagged { .. } | Kind::Record(_) | Kind::Choice(_) | Kind::Sequence(..)
            )
        {
            return Err("RPC 值嵌套超过 100 层".into());
        }
        match &node.kind {
            Kind::Scalar | Kind::Bool | Kind::Char => {
                io.transfer(mem)?;
                if matches!(node.kind, Kind::Bool) && mem[0] > 1 {
                    return Err("RPC Bool 无效".into());
                }
                if matches!(node.kind, Kind::Char)
                    && char::from_u32(u32::from_le_bytes(mem.try_into().unwrap())).is_none()
                {
                    return Err("RPC Char 无效".into());
                }
                Ok(())
            }
            Kind::Bytes(text) => io.bytes(mem, *text),
            Kind::Tagged {
                short,
                offset,
                arms,
            } => {
                let tag = io.tag(mem, *short)?;
                if let Some(child) = *arms.get(tag).ok_or("RPC 标签越界")? {
                    self.value(child, &mut mem[*offset..], io, d)?;
                }
                Ok(())
            }
            Kind::Record(fields) => io.window(|s| self.fields(fields, mem, s, d, true)),
            Kind::Choice(variants) => {
                let tag = io.tag(mem, false)?;
                let fields = variants.get(tag).ok_or("RPC 选择分支越界")?;
                io.window(|s| self.fields(fields, mem, s, d, true))
            }
            Kind::Sequence(stride, fields) => self.sequence(*stride, fields, mem, io, d),
            Kind::Alias(_) => unreachable!(),
        }
    }
    fn sequence(
        &self,
        stride: usize,
        fields: &Fields,
        mem: &mut [u8],
        io: &mut Stream,
        d: usize,
    ) -> Res<()> {
        let head = word(mem);
        let (ptr, len) = if io.heap.is_none() && head != 0 {
            let h = read(head, 24)?;
            let len = word(&h[8..]);
            if len > word(&h[16..]) {
                return Err("RPC 容器长度超过容量".into());
            }
            (word(&h), len)
        } else {
            (0, 0)
        };
        let n = io.length(len)?;
        io.charge(n.checked_mul(stride.max(1)).ok_or("RPC 容器过大")?)?;
        if n == 0 {
            return Ok(());
        }
        let mut rows = if io.heap.is_some() {
            vec![0; n * stride]
        } else {
            read(ptr, n * stride)?
        };
        let mut seen = HashSet::new();
        if stride != 0 || fields.len() == 2 {
            for i in 0..n {
                let row = &mut rows[i * stride..(i + 1) * stride];
                self.fields(fields, row, io, d, false)?;
                if fields.len() == 2 {
                    // 按本端认识的字段重新编码，同一键即便携带不同的未知尾字段也要去重。
                    let mut key = Stream::encoder();
                    self.value(fields[0].1, row, &mut key, d)?;
                    if !seen.insert(key.data) {
                        return Err("RPC Map 键重复".into());
                    }
                }
            }
        }
        if let Some(heap) = io.heap {
            let ptr = store(heap, &rows)?;
            let h = [ptr.to_le_bytes(), n.to_le_bytes(), n.to_le_bytes()].concat();
            mem.copy_from_slice(&store(heap, &h)?.to_le_bytes());
        }
        Ok(())
    }
}

fn word(d: &[u8]) -> usize {
    usize::from_le_bytes(d[..8].try_into().unwrap())
}
fn read(ptr: usize, n: usize) -> Res<Vec<u8>> {
    guard::copy_in(ptr, n).ok_or_else(|| "无法读取 RPC 参数".into())
}
fn store(heap: &Heap, b: &[u8]) -> Res<usize> {
    let p = heap.alloc(b.len(), 8)?;
    copy_out(p, b)?;
    Ok(p)
}

struct Stream<'a> {
    data: Vec<u8>,
    pos: usize,
    end: usize,
    heap: Option<&'a Heap>,
    left: usize,
}
impl Stream<'_> {
    fn encoder() -> Self {
        Self {
            data: vec![],
            pos: 0,
            end: MAX_BYTES,
            heap: None,
            left: MAX_MEMORY,
        }
    }
    fn charge(&mut self, n: usize) -> Res<()> {
        self.left = self.left.checked_sub(n).ok_or("RPC 内存超过 64 MiB")?;
        Ok(())
    }
    fn transfer(&mut self, buf: &mut [u8]) -> Res<()> {
        if buf.len() > self.end - self.pos {
            return Err("RPC 数据截断或过长".into());
        }
        let next = self.pos + buf.len();
        if self.heap.is_some() {
            buf.copy_from_slice(&self.data[self.pos..next]);
        } else {
            self.data.extend_from_slice(buf);
        }
        self.pos = next;
        Ok(())
    }
    fn length(&mut self, n: usize) -> Res<usize> {
        let mut buf = u32::try_from(n).map_err(|_| "RPC 长度溢出")?.to_le_bytes();
        self.transfer(&mut buf)?;
        Ok(u32::from_le_bytes(buf) as usize)
    }
    fn tag(&mut self, m: &mut [u8], short: bool) -> Res<usize> {
        if short && m[1..4] != [0; 3] {
            return Err("RPC 标签越界".into());
        }
        self.transfer(&mut m[..if short { 1 } else { 4 }])?;
        Ok(u32::from_le_bytes(m[..4].try_into().unwrap()) as usize)
    }
    fn bytes(&mut self, m: &mut [u8], text: bool) -> Res<()> {
        let n = self.length(word(&m[8..]))?;
        if n > self.end - self.pos {
            return Err("RPC 字节数无效".into());
        }
        self.charge(n)?;
        if let Some(heap) = self.heap {
            let bytes = &self.data[self.pos..self.pos + n];
            if text {
                std::str::from_utf8(bytes).map_err(|_| "RPC String 不是 UTF-8")?;
            }
            let p = if n == 0 { 0 } else { store(heap, bytes)? };
            m[..8].copy_from_slice(&p.to_le_bytes());
            m[8..].copy_from_slice(&n.to_le_bytes());
            self.pos += n;
            Ok(())
        } else {
            let mut bytes = read(word(m), n)?;
            if text {
                std::str::from_utf8(&bytes).map_err(|_| "RPC String 不是 UTF-8")?;
            }
            self.transfer(&mut bytes)
        }
    }
    fn window(&mut self, visit: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        let pos = self.pos;
        let n = self.length(0)?;
        let end = self.end;
        if self.heap.is_some() {
            if n > end - self.pos {
                return Err("RPC 记录或分支越界".into());
            }
            self.end = self.pos + n;
        }
        visit(self)?;
        if self.heap.is_some() {
            self.pos = self.end;
            self.end = end;
        } else {
            self.data[pos..pos + 4].copy_from_slice(&((self.pos - pos - 4) as u32).to_le_bytes());
        }
        Ok(())
    }
}
