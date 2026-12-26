//! Read direct imports without loading or running the candidate.
use super::*;
use object::{
    elf, pe,
    read::{
        elf::{Dyn, ElfFile64, FileHeader, ProgramHeader},
        pe::PeFile64,
    },
    LittleEndian as LE,
};

#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub target: Platform,
    pub library: bool,
    pub imports: BTreeSet<String>,
    pub local_search: bool,
}
impl Image {
    fn add(&mut self, raw: &[u8]) -> Result<()> {
        let name = std::str::from_utf8(raw)?;
        let name = if self.target == Platform::WindowsX64 {
            name.to_ascii_lowercase()
        } else {
            name.to_owned()
        };
        ensure!(
            part(&name) && self.imports.len() < 4096,
            "unsupported dependency name"
        );
        self.imports.insert(name);
        Ok(())
    }
}
pub fn inspect(bytes: &[u8]) -> Result<Image> {
    if bytes.starts_with(b"MZ") {
        let file = PeFile64::parse(bytes)?;
        let h = file.nt_headers();
        let flags = h.file_header.characteristics.get(LE);
        ensure!(
            h.file_header.machine.get(LE) == pe::IMAGE_FILE_MACHINE_AMD64
                && flags & pe::IMAGE_FILE_EXECUTABLE_IMAGE != 0,
            "expected x64 PE"
        );
        let mut image = Image {
            target: Platform::WindowsX64,
            library: flags & pe::IMAGE_FILE_DLL != 0,
            imports: BTreeSet::new(),
            local_search: true,
        };
        ensure!(
            image.library || h.optional_header.address_of_entry_point.get(LE) != 0,
            "missing PE entry"
        );
        ensure!(
            file.data_directory(pe::IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT)
                .is_none()
                && file
                    .data_directory(pe::IMAGE_DIRECTORY_ENTRY_COM_DESCRIPTOR)
                    .is_none(),
            "delayed or managed imports unsupported"
        );
        if let Some(t) = file.import_table()? {
            let mut desc = t.descriptors()?;
            while let Some(d) = desc.next()? {
                image.add(t.name(d.name.get(LE))?)?;
            }
        }
        return Ok(image);
    }
    let file = ElfFile64::<LE>::parse(bytes)?;
    let h = file.elf_header();
    ensure!(
        h.e_machine(LE) == elf::EM_X86_64 && matches!(h.e_type(LE), elf::ET_DYN | elf::ET_EXEC),
        "expected x64 ELF"
    );
    let ph = file.elf_program_headers();
    let mut interp = false;
    let mut dynamic = None;
    for p in ph {
        if let Some(path) = p.interpreter(LE, bytes)? {
            ensure!(
                !interp
                    && matches!(
                        path,
                        b"/lib64/ld-linux-x86-64.so.2"
                            | b"/lib/x86_64-linux-gnu/ld-linux-x86-64.so.2"
                    ),
                "unsupported ELF interpreter"
            );
            interp = true;
        }
        if let Some(d) = p.dynamic(LE, bytes)? {
            ensure!(dynamic.replace(d).is_none(), "duplicate PT_DYNAMIC");
        }
    }
    let mut image = Image {
        target: Platform::LinuxX64,
        library: h.e_type(LE) == elf::ET_DYN && !interp,
        imports: BTreeSet::new(),
        local_search: false,
    };
    ensure!(image.library || h.e_entry(LE) != 0, "missing ELF entry");
    if let Some(d) = dynamic {
        let end = d
            .iter()
            .position(|v| v.d_tag(LE) == elf::DT_NULL)
            .context("unterminated dynamic table")?;
        ensure!(end <= 4096, "too many dynamic entries");
        let d = &d[..end];
        let one = |tag| -> Result<u64> {
            let mut values = d.iter().filter(|v| v.d_tag(LE) == tag);
            let n = values.next().context("missing dynamic entry")?.d_val(LE);
            ensure!(values.next().is_none(), "duplicate dynamic entry");
            Ok(n)
        };
        let address = one(elf::DT_STRTAB)?;
        let size = one(elf::DT_STRSZ)?;
        let table = ph
            .iter()
            .filter(|p| p.p_type(LE) == elf::PT_LOAD)
            .find_map(|p| p.data_range(LE, bytes, address, size).ok().flatten())
            .context("invalid ELF string table")?;
        for v in d {
            match v.d_tag(LE) {
                elf::DT_NEEDED | elf::DT_RUNPATH | elf::DT_RPATH => {
                    let s = table
                        .get(v.d_val(LE) as usize..)
                        .context("invalid name offset")?;
                    let end = s
                        .iter()
                        .take(101)
                        .position(|&n| n == 0)
                        .context("unterminated name")?;
                    if v.d_tag(LE) == elf::DT_NEEDED {
                        image.add(&s[..end])?;
                    } else {
                        ensure!(
                            !image.local_search && &s[..end] == b"$ORIGIN",
                            "untrusted library search path"
                        );
                        image.local_search = true;
                    }
                }
                elf::DT_AUDIT | elf::DT_DEPAUDIT | elf::DT_FILTER | elf::DT_AUXILIARY => {
                    bail!("unsupported dynamic loader option")
                }
                _ => {}
            }
        }
    }
    Ok(image)
}
