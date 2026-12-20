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
        eprintln!("用法：xrt-inspect <线.xs>");
        std::process::exit(2);
    };
    let img = match MappedImage::load(&path) {
        Ok(img) => img,
        Err(e) => {
            eprintln!("映射失败：{e}");
            std::process::exit(1);
        }
    };
    let info = img.info();
    let base = img.base() as usize;
    println!("镜像 {}", path.display());
    println!(
        "  文件 {} 字节，映射后 {} 字节",
        info.file_size, info.image_size
    );
    println!(
        "  首选基址 {:#x}，实际基址 {base:#x}，修正重定位 {} 处",
        info.preferred_base, info.relocations
    );
    println!("  导入的 DLL：无；入口函数：无；TLS：无");
    println!("  异常展开表 {} 项（已登记）", info.unwind_entries);
    println!("节：");
    for s in &info.sections {
        println!(
            "  {:<8} RVA {:#07x}  {:>6} 字节  {}",
            s.name, s.rva, s.size, s.protect
        );
    }
    println!("导出：");
    for (name, rva) in &info.exports {
        println!("  {name:<16} RVA {rva:#07x}");
    }

    let desc = unsafe { &*img.desc() };
    let name = img.name().unwrap_or("<无效线名>");
    println!("ABI v{}", desc.abi_version);
    if desc.abi_version >= x_abi::v5::VERSION {
        // MappedImage 已核对扩展头部的范围与对齐，不在这里追踪表内的指针。
        let ext = unsafe { &*img.desc().cast::<x_abi::v5::Descriptor>() };
        println!(
            "线版本 {}，状态区 {} 字节 / 对齐 {}，激活帧 {} 字节 / 对齐 {}，扩展表 {} 项",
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
    println!("线 `{name}` 的激活函数位于 RVA {rva:#x}，开头 64 字节 x86-64 机器码：");
    for chunk in img.bytes(rva, 64).chunks(16) {
        println!("  {}", hex(chunk));
    }
}
