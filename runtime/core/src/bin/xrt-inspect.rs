//! 用自研映射器映射一份线镜像，展示映射过程和其中的机器码。
//!
//! `target/release/xrt-inspect.exe <线.xs>`

use std::path::PathBuf;
use x_runtime::mapper::MappedImage;

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn main() {
    let Some(path) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: xrt-inspect <strand.xs>");
        std::process::exit(2);
    };
    let img = match MappedImage::load(&path) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("mapping failed: {e}");
            std::process::exit(1);
        }
    };
    let info = img.info();
    let base = img.base() as usize;
    println!("image {}", path.display());
    println!(
        "  {} bytes on disk, {} bytes mapped",
        info.file_size, info.image_size
    );
    println!(
        "  preferred base {:#x}, actual base {base:#x}, {} relocations applied",
        info.preferred_base, info.relocations
    );
    println!("  imported DLLs: none; entry function: none; TLS: none");
    println!(
        "  exception unwind table: {} entries (registered)",
        info.unwind_entries
    );
    println!("sections:");
    for s in &info.sections {
        println!(
            "  {:<8} RVA {:#07x}  {:>6} bytes  {}",
            s.name, s.rva, s.size, s.protect
        );
    }
    println!("exports:");
    for (name, rva) in &info.exports {
        println!("  {name:<16} RVA {rva:#07x}");
    }

    let desc = unsafe { &*img.desc() };
    let name = img.name().unwrap_or("<invalid strand name>");
    println!("ABI v{}", desc.abi_version);
    if desc.abi_version >= x_abi::v5::VERSION {
        // MappedImage 已核对扩展头部的范围与对齐，不在这里追踪表内的指针。
        let ext = unsafe { &*img.desc().cast::<x_abi::v5::Descriptor>() };
        println!(
            "strand version {}, state {} bytes / align {}, activation frame {} bytes / align {}, extension table {} entries",
            ext.version,
            ext.state_size,
            ext.state_align,
            desc.frame_size,
            desc.frame_align,
            ext.count
        );
    }
    let activate = desc.activate as usize;
    let rva = activate - base;
    println!(
        "activation function of strand `{name}` is at RVA {rva:#x}; first 64 bytes of x86-64 code:"
    );
    for chunk in img.bytes(rva, 64).chunks(16) {
        println!("  {}", hex(chunk));
    }
}
