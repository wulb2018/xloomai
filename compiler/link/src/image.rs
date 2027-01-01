use crate::entry_symbol;
use anyhow::{anyhow, bail, ensure, Context, Result};
use object::{
    pe, pod,
    read::{
        coff::CoffHeader,
        pe::{ExportTarget, PeFile64},
    },
    LittleEndian as LE,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

/// 静态检查 C1 产物的 PE 约束。不会执行镜像入口，完整描述符仍由宿主验证。
pub fn validate_image(bytes: &[u8]) -> Result<()> {
    let file = PeFile64::parse(bytes)?;
    let nt = file.nt_headers();
    ensure!(
        nt.file_header.machine.get(LE) == pe::IMAGE_FILE_MACHINE_AMD64
            && nt.file_header.characteristics.get(LE) & pe::IMAGE_FILE_DLL != 0,
        "expected an x64 DLL image"
    );
    let opt = &nt.optional_header;
    ensure!(
        opt.address_of_entry_point.get(LE) == 0,
        "a strand image cannot have a DllMain"
    );
    ensure!(
        opt.section_alignment.get(LE) == 4096
            && (1..=256 << 20).contains(&opt.size_of_image.get(LE)),
        "invalid section alignment or size in the image"
    );
    for dir in [
        pe::IMAGE_DIRECTORY_ENTRY_IMPORT,
        pe::IMAGE_DIRECTORY_ENTRY_DELAY_IMPORT,
        pe::IMAGE_DIRECTORY_ENTRY_TLS,
        pe::IMAGE_DIRECTORY_ENTRY_LOAD_CONFIG,
        pe::IMAGE_DIRECTORY_ENTRY_COM_DESCRIPTOR,
    ] {
        ensure!(
            file.data_directory(dir).is_none(),
            "the strand image has PE directory {dir}, which the host does not support"
        );
    }
    let blocks = file
        .data_directories()
        .relocation_blocks(bytes, &file.section_table())?
        .context("the strand image has no base relocations")?;
    let mut next = 0;
    for block in blocks {
        let block = block?;
        let page = block.virtual_address();
        ensure!(
            page % 4096 == 0 && page >= next,
            "damaged base relocation table: page {page:#x} is misaligned or out of order"
        );
        next = page
            .checked_add(4096)
            .context("relocation page out of bounds")?;
        for r in block {
            ensure!(
                r.typ == pe::IMAGE_REL_BASED_DIR64
                    && r.virtual_address <= opt.size_of_image.get(LE).saturating_sub(8),
                "damaged base relocation table: position {:#x}, type {}",
                r.virtual_address,
                r.typ
            );
        }
    }
    let exports = file
        .export_table()?
        .context("missing export table")?
        .exports()?;
    ensure!(
        exports.len() == 1 && exports[0].name == Some(entry_symbol().as_bytes()),
        "a strand image must export only {}",
        entry_symbol()
    );
    let ExportTarget::Address(rva) = exports[0].target else {
        bail!("forwarded exports are not allowed")
    };
    let sections = file.section_table();
    let exec = pe::IMAGE_SCN_MEM_EXECUTE;
    let wx = exec | pe::IMAGE_SCN_MEM_WRITE;
    for s in sections.iter() {
        ensure!(
            s.characteristics.get(LE) & wx != wx,
            "a section is both writable and executable"
        );
    }
    ensure!(
        sections
            .section_containing(rva)
            .is_some_and(|s| s.characteristics.get(LE) & exec != 0),
        "the strand entry is not in a code section"
    );
    Ok(())
}

// 在输出目录内独占一个临时子目录。只有链接、校验成功后才替换最终产物。
struct Stage(PathBuf);
impl Stage {
    fn new(parent: &Path) -> Result<Self> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        loop {
            let seq = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".x-link-{}-{seq}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0.join("strand.obj"));
        let _ = fs::remove_file(self.0.join("strand.xs"));
        let _ = fs::remove_dir(&self.0);
    }
}

// 要在任意偏移的字节上就地排序，所以必须和文件里的记录一样大，而且不要求对齐。
const _: () =
    assert!(size_of::<pe::ImageRelocation>() == 10 && align_of::<pe::ImageRelocation>() == 1);

/// 把每个节的重定位按地址排好。
///
/// LLD 写基址重定位表时，先拿第一条的页号，然后才排序（`Writer::addBaserelBlocks`）。
/// 指针跨页、第一条又不在最低页时，整块的偏移和类型都会写错，镜像要到织入时才发现是坏的。
fn sort_relocations(object: &mut [u8]) -> Result<()> {
    let start = object.as_ptr() as usize;
    let data = &*object;
    let mut offset = 0;
    let header = pe::ImageFileHeader::parse(data, &mut offset)?;
    let mut tables = vec![];
    for section in header.sections(data, offset)?.iter() {
        // 超过 65535 条时，第一条存的是总数，这里拿到的表已经不含它。
        let table = section.coff_relocations(data)?;
        if !table.is_empty() {
            tables.push((table.as_ptr() as usize - start, table.len()));
        }
    }
    for (at, len) in tables {
        let (table, _) = pod::slice_from_bytes_mut::<pe::ImageRelocation>(&mut object[at..], len)
            .map_err(|()| {
            anyhow!("the relocation table of the object file is out of bounds")
        })?;
        table.sort_by_key(|r| r.virtual_address.get(LE));
    }
    Ok(())
}

/// 把编译器产生的可信 COFF 对象写成镜像，检查通过以后才替换 `out`。
///
/// 环境变量 `X_RUST_LLD` 写了 rust-lld 的路径时改用它链接，用来和 `pe.rs` 对照；空的当作没写。
pub fn link(object: &[u8], out: &Path) -> Result<()> {
    ensure!(
        out.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xs")),
        "the output file must end in `.xs`"
    );
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let stage = Stage::new(parent)?;
    let image = stage.0.join("strand.xs");
    match env::var_os("X_RUST_LLD").filter(|p| !p.is_empty()) {
        Some(lld) => {
            with_lld(object, &stage.0, Path::new(&lld))?;
            validate_image(&fs::read(&image)?)?;
        }
        None => {
            let bytes = crate::pe::image(object, entry_symbol()).context("linking failed")?;
            validate_image(&bytes)?;
            fs::write(&image, bytes)?;
        }
    }
    fs::rename(image, out).with_context(|| format!("cannot write {}", out.display()))
}

fn with_lld(object: &[u8], dir: &Path, lld: &Path) -> Result<()> {
    let mut object = object.to_vec();
    sort_relocations(&mut object).context("invalid object file")?;
    fs::write(dir.join("strand.obj"), object)?;
    let result = Command::new(lld)
        .current_dir(dir)
        .args([
            "-flavor",
            "link",
            "/dll",
            "/machine:x64",
            "/noentry",
            "/opt:noicf",
            "/nodefaultlib",
            "/noimplib",
            "/dynamicbase",
            "/timestamp:0",
            "/out:strand.xs",
            "/wx",
        ])
        .arg(format!("/export:{}", entry_symbol()))
        .arg("strand.obj")
        .output()
        .with_context(|| format!("cannot start {}", lld.display()))?;
    ensure!(
        result.status.success(),
        "linking failed {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}
