//! 把编译器产生的一个目标文件写成镜像，不需要外面的链接器。
//!
//! 线的目标文件很简单：没有导入，没有展开表，只导出一个入口。这里只支持这些，遇到别的就报错。
//! 排法和 LLD 一样，同一个目标文件得到的镜像逐字节相同（`X_RUST_LLD` 可以换回 LLD 来对照）。

use anyhow::{anyhow, bail, ensure, Context, Result};
use object::{
    pe,
    read::coff::{CoffHeader, ImageSymbol},
    LittleEndian as LE,
};

const BASE: u64 = 0x1_8000_0000;
const PAGE: u32 = 4096;
const FILE_ALIGN: u32 = 512;
/// PE 头的位置，前面是 DOS 头和下面的 `STUB`。
const HEADER: u32 = 0x78;
/// 在 DOS 里运行时打印一句话就退出。
const STUB: &[u8] = b"\x0e\x1f\xba\x0e\x00\xb4\x09\xcd\x21\xb8\x01\x4c\xcd\x21This program cannot be run in DOS mode.$\0\0";
const DLL_NAME: &str = "strand.xs";

/// 镜像里的一节。`data` 是文件里有的内容，`size` 还包括后面全是 0 的部分。
struct Out {
    name: &'static str,
    flags: u32,
    data: Vec<u8>,
    size: u32,
    rva: u32,
}

const TEXT: usize = 0;
const RDATA: usize = 1;
const DATA: usize = 2;

/// 目标文件里的一节放到了哪里。
#[derive(Clone, Copy)]
struct Place {
    out: usize,
    at: u32,
    len: u32,
}

pub(crate) fn image(object: &[u8], entry: &str) -> Result<Vec<u8>> {
    let mut offset = 0;
    let header = pe::ImageFileHeader::parse(object, &mut offset)?;
    ensure!(
        header.machine.get(LE) == pe::IMAGE_FILE_MACHINE_AMD64,
        "the object file is not x64"
    );
    let sections = header.sections(object, offset)?;
    let symbols = header.symbols(object)?;

    let read = pe::IMAGE_SCN_CNT_INITIALIZED_DATA | pe::IMAGE_SCN_MEM_READ;
    let mut outs = [
        (
            ".text",
            pe::IMAGE_SCN_CNT_CODE | pe::IMAGE_SCN_MEM_READ | pe::IMAGE_SCN_MEM_EXECUTE,
        ),
        (".rdata", read),
        (".data", read | pe::IMAGE_SCN_MEM_WRITE),
    ]
    .map(|(name, flags)| Out {
        name,
        flags,
        data: vec![],
        size: 0,
        rva: 0,
    });

    // 名字里 `$` 后面的部分只用来排序，例如 `.rdata$cst16`。全是 0 的节要放在最后。
    let mut order = vec![];
    for (index, s) in sections.enumerate() {
        let flags = s.characteristics.get(LE);
        let name = String::from_utf8_lossy(s.name(symbols.strings())?).into_owned();
        if flags & (pe::IMAGE_SCN_LNK_REMOVE | pe::IMAGE_SCN_LNK_INFO) != 0
            || s.size_of_raw_data.get(LE) == 0
        {
            continue;
        }
        let (head, tail) = name.split_once('$').unwrap_or((&name, ""));
        let out = match head {
            ".text" => TEXT,
            ".rdata" => RDATA,
            ".data" | ".bss" => DATA,
            _ => bail!("the object file has an unknown section {name}"),
        };
        let zero = flags & pe::IMAGE_SCN_CNT_UNINITIALIZED_DATA != 0;
        let wx = pe::IMAGE_SCN_MEM_WRITE | pe::IMAGE_SCN_MEM_EXECUTE;
        ensure!(
            flags & wx == outs[out].flags & wx && (!zero || out == DATA),
            "the permissions of section {name} do not match its name"
        );
        order.push((out, zero, tail.to_string(), index, s));
    }
    order.sort_by(|a, b| (a.0, a.1, &a.2, a.3 .0).cmp(&(b.0, b.1, &b.2, b.3 .0)));

    let mut places: Vec<Option<Place>> = vec![None; sections.len()];
    for (out, zero, _, index, s) in &order {
        let o = &mut outs[*out];
        let align = match s.characteristics.get(LE) & pe::IMAGE_SCN_ALIGN_MASK {
            0 => 16,
            bits => 1 << ((bits >> 20) - 1),
        };
        let at = up(o.size, align)?;
        let len = s.size_of_raw_data.get(LE);
        o.size = at.checked_add(len).context("the image is too large")?;
        if !zero {
            let data = s
                .coff_data(object)
                .map_err(|()| anyhow!("section data in the object file is out of bounds"))?;
            ensure!(
                data.len() == len as usize,
                "section data in the object file has the wrong length"
            );
            o.data.resize(at as usize, fill(o.flags));
            o.data.extend_from_slice(data);
        }
        places[index.0 - 1] = Some(Place { out: *out, at, len });
    }

    // 导出表接在只读数据后面，里面的地址等每一节的位置定了再填。
    let export = outs[RDATA].size;
    let names = export + 40;
    let table = names + DLL_NAME.len() as u32 + 1;
    let entry_name = table + 10;
    outs[RDATA].size = entry_name + entry.len() as u32 + 1;
    let export_size = outs[RDATA].size - export;
    let size = outs[RDATA].size as usize;
    outs[RDATA].data.resize(size, 0);

    let mut next = PAGE;
    for o in outs.iter_mut().filter(|o| o.size != 0) {
        o.rva = next;
        next = up(
            next.checked_add(o.size).context("the image is too large")?,
            PAGE,
        )?;
    }

    // 一个符号在镜像里的位置。
    let place = |section: object::SectionIndex, value: u32| -> Result<u32> {
        let p = places
            .get(section.0.wrapping_sub(1))
            .copied()
            .flatten()
            .context("the symbol points to a section that is not in the image")?;
        ensure!(value <= p.len, "symbol out of bounds");
        Ok(outs[p.out].rva + p.at + value)
    };
    let rva = |index: object::SymbolIndex| -> Result<u32> {
        let s = symbols.symbol(index)?;
        let section = s.section().with_context(|| {
            let name = s.name(symbols.strings()).unwrap_or_default();
            format!("cannot find symbol {}", String::from_utf8_lossy(name))
        })?;
        place(section, s.value())
    };

    let mut patches: Vec<(usize, usize, Vec<u8>)> = vec![];
    let mut absolute: Vec<u32> = vec![];
    for (.., index, s) in &order {
        let Some(p) = places[index.0 - 1] else {
            continue;
        };
        for r in s.coff_relocations(object)? {
            let inner = r.virtual_address.get(LE);
            let target = rva(r.symbol())?;
            let typ = r.typ.get(LE);
            let len = if typ == pe::IMAGE_REL_AMD64_ADDR64 {
                8
            } else {
                4
            };
            // 目标文件是坏的时候，地址可能落在这一节以外，甚至加起来溢出。
            ensure!(
                inner
                    .checked_add(len as u32)
                    .is_some_and(|end| end <= p.len),
                "relocation out of bounds"
            );
            let at = p.at as usize + inner as usize;
            let old = outs[p.out]
                .data
                .get(at..at + len)
                .context("relocation out of bounds")?;
            let bytes = match typ {
                pe::IMAGE_REL_AMD64_ADDR64 => {
                    absolute.push(outs[p.out].rva + at as u32);
                    let add = u64::from_le_bytes(old.try_into()?);
                    (BASE + u64::from(target))
                        .wrapping_add(add)
                        .to_le_bytes()
                        .to_vec()
                }
                pe::IMAGE_REL_AMD64_ADDR32NB => {
                    let add = u32::from_le_bytes(old.try_into()?);
                    target.wrapping_add(add).to_le_bytes().to_vec()
                }
                pe::IMAGE_REL_AMD64_REL32..=pe::IMAGE_REL_AMD64_REL32_5 => {
                    let add = i64::from(i32::from_le_bytes(old.try_into()?));
                    let from = outs[p.out].rva + at as u32 + 4;
                    let extra = i64::from(typ - pe::IMAGE_REL_AMD64_REL32);
                    let far = i64::from(target) + add - i64::from(from) - extra;
                    i32::try_from(far)
                        .context("the jump is too far")?
                        .to_le_bytes()
                        .to_vec()
                }
                _ => bail!("unsupported relocation type {typ}"),
            };
            patches.push((p.out, at, bytes));
        }
    }

    let mut found = None;
    for (index, s) in symbols.iter() {
        if s.storage_class() == pe::IMAGE_SYM_CLASS_EXTERNAL
            && s.name(symbols.strings())? == entry.as_bytes()
        {
            found = Some(rva(index)?);
        }
    }
    let entry_rva = found.with_context(|| format!("the object file has no {entry}"))?;

    let base = outs[RDATA].rva;
    let mut e = vec![];
    // 属性、时间、版本。
    e.extend([0; 12]);
    for v in [
        base + names,
        1, // 编号从 1 开始
        1, // 一个函数
        1, // 一个名字
        base + table,
        base + table + 4,
        base + table + 8,
    ] {
        put(&mut e, v);
    }
    e.extend_from_slice(DLL_NAME.as_bytes());
    e.push(0);
    put(&mut e, entry_rva);
    put(&mut e, base + entry_name);
    e.extend([0; 2]);
    e.extend_from_slice(entry.as_bytes());
    patches.push((RDATA, export as usize, e));

    for (out, at, bytes) in patches {
        outs[out].data[at..at + bytes.len()].copy_from_slice(&bytes);
    }

    let mut all: Vec<Out> = outs.into_iter().filter(|o| o.size != 0).collect();
    let reloc = relocations(absolute);
    let reloc_dir = (next, reloc.len() as u32);
    ensure!(
        !reloc.is_empty(),
        "the strand image has no base relocations"
    );
    all.push(Out {
        name: ".reloc",
        flags: read | pe::IMAGE_SCN_MEM_DISCARDABLE,
        size: reloc.len() as u32,
        data: reloc,
        rva: next,
    });
    write(&all, (base + export, export_size), reloc_dir)
}

/// 基址重定位表：每页一块，每项两个字节，凑不满四个字节时补一个空项。
fn relocations(mut at: Vec<u32>) -> Vec<u8> {
    at.sort_unstable();
    let mut out = vec![];
    for page in at.chunk_by(|a, b| a / PAGE == b / PAGE) {
        put(&mut out, page[0] / PAGE * PAGE);
        put(&mut out, 8 + (page.len() as u32 * 2).next_multiple_of(4));
        for a in page {
            out.extend((pe::IMAGE_REL_BASED_DIR64 << 12 | (a % PAGE) as u16).to_le_bytes());
        }
        if page.len() % 2 == 1 {
            out.extend([0; 2]);
        }
    }
    out
}

fn write(sections: &[Out], export: (u32, u32), reloc: (u32, u32)) -> Result<Vec<u8>> {
    let last = sections.last().context("the image is empty")?;
    let image_size = up(last.rva + last.size, PAGE)?;
    let raw = |o: &Out| up(o.data.len() as u32, FILE_ALIGN);
    let sum = |flag: u32| -> Result<u32> {
        let mut n = 0;
        for o in sections.iter().filter(|o| o.flags & flag != 0) {
            n += raw(o)?;
        }
        Ok(n)
    };
    let header_size = up(HEADER + 24 + 240 + 40 * sections.len() as u32, FILE_ALIGN)?;

    let mut b = vec![];
    let half = |b: &mut Vec<u8>, v: u16| b.extend(v.to_le_bytes());
    // DOS 头。
    for v in [0x5a4d, HEADER as u16, 1, 0, 4] {
        half(&mut b, v);
    }
    b.resize(0x18, 0);
    half(&mut b, 0x40);
    b.resize(0x3c, 0);
    put(&mut b, HEADER);
    b.extend_from_slice(STUB);
    debug_assert_eq!(b.len(), HEADER as usize);

    b.extend_from_slice(b"PE\0\0");
    half(&mut b, pe::IMAGE_FILE_MACHINE_AMD64);
    half(&mut b, sections.len() as u16);
    // 时间、符号表的位置和个数。时间写 0，同样的内容得到同样的镜像。
    b.extend([0; 12]);
    half(&mut b, 240);
    half(
        &mut b,
        pe::IMAGE_FILE_EXECUTABLE_IMAGE | pe::IMAGE_FILE_LARGE_ADDRESS_AWARE | pe::IMAGE_FILE_DLL,
    );

    half(&mut b, pe::IMAGE_NT_OPTIONAL_HDR64_MAGIC);
    b.extend([14, 0]);
    put(&mut b, sum(pe::IMAGE_SCN_CNT_CODE)?);
    put(&mut b, sum(pe::IMAGE_SCN_CNT_INITIALIZED_DATA)?);
    put(&mut b, 0);
    put(&mut b, 0); // 没有入口函数
    put(&mut b, sections[0].rva);
    b.extend(BASE.to_le_bytes());
    put(&mut b, PAGE);
    put(&mut b, FILE_ALIGN);
    for v in [6, 0, 0, 0, 6, 0] {
        half(&mut b, v); // 系统、镜像、子系统的版本
    }
    put(&mut b, 0);
    put(&mut b, image_size);
    put(&mut b, header_size);
    put(&mut b, 0); // 校验和
    half(&mut b, pe::IMAGE_SUBSYSTEM_WINDOWS_GUI);
    half(
        &mut b,
        pe::IMAGE_DLLCHARACTERISTICS_HIGH_ENTROPY_VA
            | pe::IMAGE_DLLCHARACTERISTICS_DYNAMIC_BASE
            | pe::IMAGE_DLLCHARACTERISTICS_NX_COMPAT,
    );
    for v in [1u64 << 20, 4096, 1 << 20, 4096] {
        b.extend(v.to_le_bytes()); // 栈和堆的大小，对镜像没有用
    }
    put(&mut b, 0);
    put(&mut b, 16);
    let mut dirs = [(0, 0); 16];
    dirs[pe::IMAGE_DIRECTORY_ENTRY_EXPORT] = export;
    dirs[pe::IMAGE_DIRECTORY_ENTRY_BASERELOC] = reloc;
    for (at, len) in dirs {
        put(&mut b, at);
        put(&mut b, len);
    }

    let mut at = header_size;
    for o in sections {
        let mut name = [0; 8];
        name[..o.name.len()].copy_from_slice(o.name.as_bytes());
        b.extend(name);
        put(&mut b, o.size);
        put(&mut b, o.rva);
        put(&mut b, raw(o)?);
        put(&mut b, if o.data.is_empty() { 0 } else { at });
        b.extend([0; 12]);
        put(&mut b, o.flags);
        at += raw(o)?;
    }
    b.resize(header_size as usize, 0);
    for o in sections {
        let end = b.len() + raw(o)? as usize;
        b.extend_from_slice(&o.data);
        b.resize(end, fill(o.flags));
    }
    Ok(b)
}

/// 空隙里填什么。代码之间填断点指令，跑飞了马上停下。
fn fill(flags: u32) -> u8 {
    if flags & pe::IMAGE_SCN_CNT_CODE != 0 {
        0xcc
    } else {
        0
    }
}

fn put(b: &mut Vec<u8>, v: u32) {
    b.extend(v.to_le_bytes());
}

fn up(v: u32, to: u32) -> Result<u32> {
    v.checked_next_multiple_of(to)
        .context("the image is too large")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_image;
    use object::{
        read::pe::{ExportTarget, PeFile64},
        write::{Object, Relocation, StandardSection, Symbol, SymbolId, SymbolSection},
        Architecture, BinaryFormat, Endianness, RelocationFlags, SymbolFlags, SymbolKind,
        SymbolScope,
    };

    const ENTRY: &str = "x_strand_v0";

    fn object() -> Object<'static> {
        Object::new(BinaryFormat::Coff, Architecture::X86_64, Endianness::Little)
    }

    fn symbol(o: &mut Object, name: &str, section: SymbolSection, value: u64) -> SymbolId {
        o.add_symbol(Symbol {
            name: name.into(),
            value,
            size: 0,
            kind: SymbolKind::Text,
            scope: SymbolScope::Dynamic,
            weak: false,
            section,
            flags: SymbolFlags::None,
        })
    }

    fn add(o: &mut Object, at: StandardSection, name: &str, data: &[u8], align: u64) -> SymbolId {
        let section = o.section_id(at);
        let offset = o.append_section_data(section, data, align);
        symbol(o, name, SymbolSection::Section(section), offset)
    }

    fn reloc(o: &mut Object, at: StandardSection, offset: u64, symbol: SymbolId, typ: u16) {
        let section = o.section_id(at);
        o.add_relocation(
            section,
            Relocation {
                offset,
                symbol,
                // 这个库按 ELF 的算法，相对地址要减去它自己的四个字节。
                addend: if typ == pe::IMAGE_REL_AMD64_REL32 {
                    -4
                } else {
                    0
                },
                flags: RelocationFlags::Coff { typ },
            },
        )
        .unwrap();
    }

    /// 镜像里某个地址开始的 `N` 个字节。
    fn at<const N: usize>(b: &[u8], rva: u32) -> [u8; N] {
        let f = PeFile64::parse(b).unwrap();
        let data = f.section_table().pe_data_at(b, rva).unwrap();
        data[..N].try_into().unwrap()
    }

    #[test]
    fn all_kinds_of_sections_and_relocations() {
        let mut o = object();
        let ret = add(&mut o, StandardSection::Text, "ret", &[0xc3], 16);
        // 从第 16 个字节开始：call ret。
        let entry = add(
            &mut o,
            StandardSection::Text,
            ENTRY,
            &[0xe8, 0, 0, 0, 0, 0xc3],
            16,
        );
        // 三页指针，倒着登记，表里仍然要按地址排好。
        let table = add(
            &mut o,
            StandardSection::ReadOnlyData,
            "table",
            &[0; 3 * 4096],
            8,
        );
        let count = add(&mut o, StandardSection::Data, "count", &[7; 8], 8);
        let bss = o.section_id(StandardSection::UninitializedData);
        let offset = o.append_section_bss(bss, 5000, 16);
        let zero = symbol(&mut o, "zero", SymbolSection::Section(bss), offset);
        let text = StandardSection::Text;
        let data = StandardSection::ReadOnlyData;
        reloc(&mut o, text, 17, ret, pe::IMAGE_REL_AMD64_REL32);
        for (offset, symbol) in [(8200, zero), (4096, count), (4088, table), (0, entry)] {
            reloc(&mut o, data, offset, symbol, pe::IMAGE_REL_AMD64_ADDR64);
        }
        reloc(&mut o, data, 16, entry, pe::IMAGE_REL_AMD64_ADDR32NB);

        let b = image(&o.write().unwrap(), ENTRY).unwrap();
        validate_image(&b).unwrap();
        let f = PeFile64::parse(b.as_slice()).unwrap();
        let sections: Vec<_> = f
            .section_table()
            .iter()
            .map(|s| {
                let name = String::from_utf8_lossy(s.raw_name()).into_owned();
                let (rva, size) = (s.virtual_address.get(LE), s.virtual_size.get(LE));
                (name, rva, size, s.size_of_raw_data.get(LE))
            })
            .collect();
        let names: Vec<_> = sections.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(names, [".text", ".rdata", ".data", ".reloc"]);
        // 全是 0 的 5000 字节只占内存，不占文件。
        assert_eq!((sections[2].2, sections[2].3), (16 + 5000, 512));

        let (code, read, write) = (sections[0].1, sections[1].1, sections[2].1);
        assert_eq!(at::<6>(&b, code + 16), [0xe8, 0xeb, 0xff, 0xff, 0xff, 0xc3]);
        assert_eq!(
            b[1535], 0xcc,
            "the end of the code section is filled with breakpoints"
        );
        let pointer = |rva| u64::from_le_bytes(at(&b, rva)) - BASE;
        assert_eq!(pointer(read), u64::from(code + 16));
        assert_eq!(pointer(read + 4088), u64::from(read));
        assert_eq!(pointer(read + 4096), u64::from(write));
        assert_eq!(pointer(read + 8200), u64::from(write + 16));
        assert_eq!(u32::from_le_bytes(at(&b, read + 16)), code + 16);

        let mut fixed = vec![];
        let mut blocks = f
            .data_directories()
            .relocation_blocks(b.as_slice(), &f.section_table())
            .unwrap()
            .unwrap();
        while let Some(block) = blocks.next().unwrap() {
            fixed.extend(block.map(|r| r.virtual_address - read));
        }
        assert_eq!(fixed, [0, 4088, 4096, 8200]);
        let exports = f.export_table().unwrap().unwrap().exports().unwrap();
        let ExportTarget::Address(rva) = exports[0].target else {
            panic!("expected no forwarding");
        };
        assert_eq!(rva, code + 16);
    }

    #[test]
    fn says_what_is_wrong() {
        let fail = |o: Object| format!("{:#}", image(&o.write().unwrap(), ENTRY).unwrap_err());
        let mut o = object();
        add(&mut o, StandardSection::Text, "other", &[0xc3], 16);
        assert_eq!(fail(o), "the object file has no x_strand_v0");

        let mut o = object();
        let text = StandardSection::Text;
        add(&mut o, text, ENTRY, &[0xe8, 0, 0, 0, 0], 16);
        let ceil = symbol(&mut o, "ceil", SymbolSection::Undefined, 0);
        reloc(&mut o, text, 1, ceil, pe::IMAGE_REL_AMD64_REL32);
        assert_eq!(fail(o), "cannot find symbol ceil");

        let mut o = object();
        let entry = add(&mut o, text, ENTRY, &[0xe8, 0, 0, 0, 0], 16);
        reloc(&mut o, text, 1, entry, pe::IMAGE_REL_AMD64_SECREL);
        assert_eq!(fail(o), "unsupported relocation type 11");

        let mut o = object();
        add(&mut o, text, ENTRY, &[0xc3], 16);
        add(&mut o, StandardSection::Tls, "local", &[1; 8], 8);
        assert_eq!(fail(o), "the object file has an unknown section .tls$");

        // 没有一个绝对地址的镜像不可能是线。
        let mut o = object();
        add(&mut o, text, ENTRY, &[0xc3], 16);
        assert_eq!(fail(o), "the strand image has no base relocations");
    }

    #[test]
    fn broken_objects_do_not_crash() {
        let mut o = object();
        let entry = add(&mut o, StandardSection::Text, ENTRY, &[0xc3; 40], 16);
        add(&mut o, StandardSection::ReadOnlyData, "p", &[0; 64], 8);
        let data = StandardSection::ReadOnlyData;
        reloc(&mut o, data, 8, entry, pe::IMAGE_REL_AMD64_ADDR64);
        let good = o.write().unwrap();
        image(&good, ENTRY).unwrap();
        // 节比要改的 8 个字节还短：节表从第 20 个字节开始，每项 40 个字节，大小在第 16 个字节。
        let mut short = good.clone();
        let header = (20..)
            .step_by(40)
            .find(|&i| short[i..].starts_with(b".rdata"))
            .unwrap();
        short[header + 16..header + 20].copy_from_slice(&3u32.to_le_bytes());
        let why = format!("{:#}", image(&short, ENTRY).unwrap_err());
        assert_eq!(why, "relocation out of bounds");
        for n in 0..good.len() {
            let _ = image(&good[..n], ENTRY);
            for bit in [1, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[n] ^= bit;
                let _ = image(&bad, ENTRY);
            }
        }
    }
}
