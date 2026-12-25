//! 把图标和清单放进 xstudio.exe。自己写 .res 文件，不用另外找资源编译器，链接器直接认。

use std::{env, fs, path::PathBuf};

const ICON: u16 = 3;
const GROUP_ICON: u16 = 14;
const MANIFEST: u16 = 24;

fn main() {
    println!("cargo:rerun-if-changed=../assets/xide.manifest");
    println!("cargo:rerun-if-changed=../x/X-IDE.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let ico = fs::read("../x/X-IDE.ico").expect("读图标");
    let mut res = Vec::new();
    // 文件以一个空的资源开头。
    add(&mut res, 0, 0, &[]);
    // .ico 的目录和资源里的目录只差最后一项：一个是数据的位置，一个是资源的编号。
    let mut group = ico[..6].to_vec();
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    for i in 0..count {
        let entry = &ico[6 + 16 * i as usize..][..16];
        let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let (size, start) = (number(8), number(12));
        add(&mut res, ICON, i + 1, &ico[start..start + size]);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&(i + 1).to_le_bytes());
    }
    add(&mut res, GROUP_ICON, 1, &group);
    add(
        &mut res,
        MANIFEST,
        1,
        &fs::read("../assets/xide.manifest").expect("读清单"),
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo 会给")).join("xide.res");
    fs::write(&out, res).expect("写资源文件");
    println!("cargo:rustc-link-arg-bin=xstudio={}", out.display());
}

fn add(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for n in [kind, id] {
        res.extend_from_slice(&[0xff, 0xff]);
        res.extend_from_slice(&n.to_le_bytes());
    }
    // 数据版本、内存标志、语言（中性）、版本、特征，都是 0。
    res.extend_from_slice(&[0; 16]);
    res.extend_from_slice(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
