//! 描述符及其所有表放入同一个只读数据对象。指针全部交给链接器重定位。
use anyhow::{ensure, Result};
use cranelift_module::{DataDescription, DataId, FuncId, Module};
use std::collections::HashSet;
use std::mem::{align_of, offset_of, size_of};
use x_abi::{self as abi, v5, FieldDesc, Fingerprint, IfaceDesc, StrandDesc, XStr};

/// 已完成物理布局的接口字段，ty 使用调用双方约定的规范类型文本。
#[derive(Clone, Copy, Debug)]
pub struct Field<'a> {
    pub name: &'a str,
    pub ty: &'a str,
    pub offset: usize,
    pub size: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Interface<'a> {
    pub name: &'a str,
    pub major: u32,
    pub fields: &'a [Field<'a>],
}

impl Interface<'_> {
    pub fn fingerprints(&self) -> Result<Vec<Fingerprint>> {
        ensure!(
            !self.name.is_empty() && !self.fields.is_empty(),
            "the interface name and field table cannot be empty"
        );
        let mut names = HashSet::new();
        let mut end = 0;
        let mut h = abi::fp_start(self.name, self.major);
        self.fields
            .iter()
            .map(|f| {
                ensure!(
                    !f.name.is_empty() && names.insert(f.name),
                    "interface {} has an empty or duplicate field name {}",
                    self.name,
                    f.name
                );
                ensure!(
                    !f.ty.is_empty() && f.offset >= end && f.size != 0,
                    "field {}.{} has an invalid type or layout",
                    self.name,
                    f.name
                );
                end = f.offset.checked_add(f.size).ok_or_else(|| {
                    anyhow::anyhow!("the offset of field {}.{} overflows", self.name, f.name)
                })?;
                h = abi::fp_field(h, f.name, f.ty, f.offset, f.size);
                Ok(Fingerprint::from_u128(h))
            })
            .collect()
    }
}

/// key 不含可选标记，该标记仅在写入镜像时追加。
#[derive(Clone, Copy, Debug)]
pub struct Port<'a> {
    pub key: &'a str,
    pub optional: bool,
    pub interface: Interface<'a>,
}

#[derive(Clone, Copy, Debug)]
pub struct Strand<'a> {
    pub name: &'a str,
    pub needs: &'a [Port<'a>],
    pub gives: &'a [Port<'a>],
    pub frame_size: usize,
    pub frame_align: usize,
}

#[derive(Default)]
pub struct Row {
    pub kind: u32,
    pub flags: u32,
    pub key: String,
    pub value: String,
    pub a: usize,
    pub b: usize,
    pub entry: Option<FuncId>,
    pub apply: Option<FuncId>,
    /// 不空时代替 `value`，按 8 对齐。
    pub data: Vec<u8>,
    /// `data` 里要填函数地址的位置。
    pub functions: Vec<(usize, FuncId)>,
}
pub struct Extension {
    pub version: u32,
    pub state_size: usize,
    pub state_align: usize,
    pub types: String,
    pub rows: Vec<Row>,
}

impl Strand<'_> {
    /// 注册与 activate 关联的静态描述符，返回入口函数要引用的数据符号。
    pub fn define(&self, module: &mut impl Module, activate: FuncId) -> Result<DataId> {
        self.define_image(module, activate, None)
    }

    pub fn define_image(
        &self,
        module: &mut impl Module,
        activate: FuncId,
        ext: Option<&Extension>,
    ) -> Result<DataId> {
        ensure!(!self.name.is_empty(), "the strand name cannot be empty");
        ensure!(
            (self.frame_size == 0 && self.frame_align == 0)
                || (self.frame_align <= 4096
                    && std::alloc::Layout::from_size_align(self.frame_size, self.frame_align)
                        .is_ok()),
            "invalid activation frame size or alignment"
        );
        let mut b = Blob::default();
        if let Some(e) = ext {
            b.table::<v5::Descriptor>(1)?;
            let version = if e.rows.iter().any(|r| r.kind == abi::v6::FEATURES) {
                abi::v6::VERSION
            } else {
                v5::VERSION
            };
            b.u32(offset_of!(StrandDesc, abi_version), version);
            b.u32(offset_of!(v5::Descriptor, version), e.version);
            b.word(offset_of!(v5::Descriptor, state_size), e.state_size);
            b.word(offset_of!(v5::Descriptor, state_align), e.state_align);
            b.text(offset_of!(v5::Descriptor, types), &e.types)?;
            if !e.rows.is_empty() {
                let start = b.table::<v5::Row>(e.rows.len())?;
                b.pointers.push((offset_of!(v5::Descriptor, rows), start));
                b.word(offset_of!(v5::Descriptor, count), e.rows.len());
                for (i, r) in e.rows.iter().enumerate() {
                    let at = start + i * size_of::<v5::Row>();
                    b.u32(at + offset_of!(v5::Row, kind), r.kind);
                    b.u32(at + offset_of!(v5::Row, flags), r.flags);
                    b.text(at + offset_of!(v5::Row, key), &r.key)?;
                    let value = at + offset_of!(v5::Row, value);
                    if r.data.is_empty() {
                        b.text(value, &r.value)?;
                    } else {
                        let start = b.table::<u64>(r.data.len().div_ceil(8))?;
                        b.bytes[start..start + r.data.len()].copy_from_slice(&r.data);
                        b.pointers.push((value + offset_of!(XStr, ptr), start));
                        b.word(value + offset_of!(XStr, len), r.data.len());
                        let moved = r.functions.iter().map(|(off, id)| (start + off, *id));
                        b.functions.extend(moved);
                    }
                    b.word(at + offset_of!(v5::Row, a), r.a);
                    b.word(at + offset_of!(v5::Row, b), r.b);
                    for (off, id) in [
                        (offset_of!(v5::Row, entry), r.entry),
                        (offset_of!(v5::Row, apply), r.apply),
                    ] {
                        if let Some(id) = id {
                            b.functions.push((at + off, id));
                        }
                    }
                }
            }
        } else {
            b.table::<StrandDesc>(1)?;
            b.u32(offset_of!(StrandDesc, abi_version), abi::ABI_VERSION);
        }
        b.text(offset_of!(StrandDesc, name), self.name)?;
        b.ports(offset_of!(StrandDesc, needs), self.needs, true)?;
        b.word(offset_of!(StrandDesc, needs_len), self.needs.len());
        b.ports(offset_of!(StrandDesc, gives), self.gives, false)?;
        b.word(offset_of!(StrandDesc, gives_len), self.gives.len());
        b.word(offset_of!(StrandDesc, frame_size), self.frame_size);
        b.word(offset_of!(StrandDesc, frame_align), self.frame_align);
        b.define(module, activate)
    }
}

#[derive(Default)]
struct Blob {
    bytes: Vec<u8>,
    pointers: Vec<(usize, usize)>,
    functions: Vec<(usize, FuncId)>,
}

impl Blob {
    // 和宿主的 MAX_IMAGE 保持一致。写入前先限制大小，重定位位置可安全转为 u32。
    fn table<T>(&mut self, count: usize) -> Result<usize> {
        let start = self.bytes.len().next_multiple_of(align_of::<T>());
        let end = start.saturating_add(size_of::<T>().saturating_mul(count));
        ensure!(
            end <= 256 << 20,
            "the strand descriptor is larger than the image size limit"
        );
        self.bytes.resize(end, 0);
        Ok(start)
    }

    fn u32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn word(&mut self, at: usize, v: usize) {
        self.bytes[at..at + 8].copy_from_slice(&(v as u64).to_le_bytes());
    }

    fn text(&mut self, at: usize, s: &str) -> Result<()> {
        let start = self.table::<u8>(s.len().max(1))?;
        self.bytes[start..start + s.len()].copy_from_slice(s.as_bytes());
        self.pointers.push((at + offset_of!(XStr, ptr), start));
        self.word(at + offset_of!(XStr, len), s.len());
        Ok(())
    }

    fn ports(&mut self, at: usize, ports: &[Port<'_>], needs: bool) -> Result<()> {
        if ports.is_empty() {
            return Ok(());
        }
        let start = self.table::<abi::Port>(ports.len())?;
        self.pointers.push((at, start));
        let mut keys = HashSet::new();
        for (i, p) in ports.iter().enumerate() {
            ensure!(
                !p.key.is_empty()
                    && p.key.len() <= 4096
                    && !p.key.ends_with('?')
                    && keys.insert(p.key),
                "invalid or duplicate port key {}",
                p.key
            );
            ensure!(
                needs || !p.optional,
                "provided port {} cannot be optional",
                p.key
            );
            let port = start + i * size_of::<abi::Port>();
            let key = if p.optional {
                format!("{}?", p.key)
            } else {
                p.key.to_owned()
            };
            self.text(port + offset_of!(abi::Port, key), &key)?;
            let iface = self.interface(&p.interface)?;
            self.pointers
                .push((port + offset_of!(abi::Port, iface), iface));
        }
        Ok(())
    }

    fn interface(&mut self, iface: &Interface<'_>) -> Result<usize> {
        let chain = iface.fingerprints()?;
        let d = self.table::<IfaceDesc>(1)?;
        self.text(d + offset_of!(IfaceDesc, name), iface.name)?;
        self.u32(d + offset_of!(IfaceDesc, major), iface.major);
        self.word(d + offset_of!(IfaceDesc, len), chain.len());
        let fields = self.table::<FieldDesc>(chain.len())?;
        let hashes = self.table::<Fingerprint>(chain.len())?;
        self.pointers
            .push((d + offset_of!(IfaceDesc, fields), fields));
        self.pointers
            .push((d + offset_of!(IfaceDesc, chain), hashes));
        for (i, (f, hash)) in iface.fields.iter().zip(chain).enumerate() {
            let field = fields + i * size_of::<FieldDesc>();
            self.text(field + offset_of!(FieldDesc, name), f.name)?;
            self.text(field + offset_of!(FieldDesc, ty), f.ty)?;
            self.word(field + offset_of!(FieldDesc, offset), f.offset);
            self.word(field + offset_of!(FieldDesc, size), f.size);
            let h = hashes + i * size_of::<Fingerprint>();
            self.bytes[h..h + 8].copy_from_slice(&hash.lo.to_le_bytes());
            self.bytes[h + 8..h + 16].copy_from_slice(&hash.hi.to_le_bytes());
        }
        Ok(d)
    }

    fn define(self, module: &mut impl Module, activate: FuncId) -> Result<DataId> {
        ensure!(
            module.target_config().pointer_bytes() == 8,
            "a strand descriptor needs a 64-bit target"
        );
        let id = module.declare_anonymous_data(false, false)?;
        let mut data = DataDescription::new();
        data.set_align(8);
        data.define(self.bytes.into_boxed_slice());
        let base = module.declare_data_in_data(id, &mut data);
        for (at, to) in self.pointers {
            data.write_data_addr(at as u32, base, to as i64);
        }
        for (off, id) in self.functions {
            let f = module.declare_func_in_data(id, &mut data);
            data.write_function_addr(off as u32, f);
        }
        let f = module.declare_func_in_data(activate, &mut data);
        data.write_function_addr(offset_of!(StrandDesc, activate) as u32, f);
        module.define_data(id, &data)?;
        Ok(id)
    }
}
