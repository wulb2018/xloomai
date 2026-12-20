use crate::entry_symbol;
use anyhow::{bail, ensure, Context, Result};
use object::{
    pe,
    read::pe::{ExportTarget, PeFile64},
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
        "需要 x64 DLL 镜像"
    );
    let opt = &nt.optional_header;
    ensure!(
        opt.address_of_entry_point.get(LE) == 0,
        "线镜像不允许有 DllMain"
    );
    ensure!(
        opt.section_alignment.get(LE) == 4096
            && (1..=256 << 20).contains(&opt.size_of_image.get(LE)),
        "镜像节对齐或尺寸无效"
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
            "线镜像带有宿主不支持的 PE 目录 {dir}"
        );
    }
    ensure!(
        file.data_directory(pe::IMAGE_DIRECTORY_ENTRY_BASERELOC)
            .is_some(),
        "线镜像缺少基址重定位"
    );
    let exports = file.export_table()?.context("没有导出表")?.exports()?;
    ensure!(
        exports.len() == 1 && exports[0].name == Some(entry_symbol().as_bytes()),
        "线镜像应只导出 {}",
        entry_symbol()
    );
    let ExportTarget::Address(rva) = exports[0].target else {
        bail!("不允许转发导出")
    };
    let sections = file.section_table();
    let exec = pe::IMAGE_SCN_MEM_EXECUTE;
    let wx = exec | pe::IMAGE_SCN_MEM_WRITE;
    for s in sections.iter() {
        ensure!(
            s.characteristics.get(LE) & wx != wx,
            "存在同时可写可执行的节"
        );
    }
    ensure!(
        sections
            .section_containing(rva)
            .is_some_and(|s| s.characteristics.get(LE) & exec != 0),
        "线入口不在代码节中"
    );
    Ok(())
}

fn linker() -> Result<PathBuf> {
    if let Some(path) = env::var_os("X_RUST_LLD") {
        return Ok(path.into());
    }
    let query = |rustc: &Path| {
        Command::new(rustc)
            .args(["--print", "sysroot", "--print", "host-tuple"])
            .output()
    };
    let info = match env::var_os("RUSTC") {
        Some(rustc) => query(Path::new(&rustc)),
        None => query(Path::new("rustc")).or_else(|err| {
            // 从编辑器直接启动 x 时，进程可能没有继承 rustup 的 PATH。
            if err.kind() == std::io::ErrorKind::NotFound {
                if let Some(home) = env::var_os("CARGO_HOME")
                    .map(PathBuf::from)
                    .or_else(|| env::home_dir().map(|p| p.join(".cargo")))
                    .filter(|p| p.is_absolute())
                {
                    return query(
                        &home
                            .join("bin")
                            .join(format!("rustc{}", env::consts::EXE_SUFFIX)),
                    );
                }
            }
            Err(err)
        }),
    }
    .context("无法查询 Rust 工具链，请安装 Rust 并将 rustc 加入 PATH，或设置 RUSTC 或 X_RUST_LLD 的绝对路径")?;
    ensure!(
        info.status.success(),
        "rustc 查询失败 {}",
        String::from_utf8_lossy(&info.stderr)
    );
    let text = std::str::from_utf8(&info.stdout)?;
    let mut lines = text.lines();
    let root = lines.next().context("rustc 未返回 sysroot")?;
    let host = lines.next().context("rustc 未返回宿主平台")?;
    Ok(Path::new(root)
        .join("lib/rustlib")
        .join(host)
        .join("bin")
        .join(format!("rust-lld{}", env::consts::EXE_SUFFIX)))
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

/// 使用 Rust 工具链自带的 LLD 链接编译器产生的可信 COFF 对象。
pub fn link(object: &[u8], out: &Path) -> Result<()> {
    ensure!(
        out.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xs")),
        "输出文件必须以 .xs 结尾"
    );
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let stage = Stage::new(parent)?;
    fs::write(stage.0.join("strand.obj"), object)?;
    let lld = linker()?;
    let result = Command::new(&lld)
        .current_dir(&stage.0)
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
        .with_context(|| format!("无法启动 {}", lld.display()))?;
    ensure!(
        result.status.success(),
        "链接失败 {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let image = stage.0.join("strand.xs");
    validate_image(&fs::read(&image)?)?;
    fs::rename(image, out).with_context(|| format!("无法写入 {}", out.display()))
}
