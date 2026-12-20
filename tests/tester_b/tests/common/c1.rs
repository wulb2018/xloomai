//! C1 测试共用：从 XIR 文本生成镜像、映射描述符、织入。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use x_abi::{Fingerprint, IfaceDesc, Port, StrandDesc, XStr};
use x_runtime::mapper::MappedImage;
use x_runtime::{Event, Runtime, State};

static SEQ: AtomicU64 = AtomicU64::new(1);

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

pub fn workdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "x-c1-{}-{}-{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn unit(text: &str) -> x_xir::Unit {
    x_codegen::read_unit(text).unwrap_or_else(|e| panic!("XIR 读入失败：{e}"))
}

pub fn build_xs(text: &str, out: &Path) {
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    x_codegen::build(&unit(text), out).unwrap_or_else(|e| panic!("生成 {} 失败：{e}", out.display()));
}

pub fn build_in(dir: &Path, name: &str, text: &str) -> PathBuf {
    let out = dir.join(name);
    build_xs(text, &out);
    out
}

pub fn map(path: &Path) -> MappedImage {
    MappedImage::load(path).unwrap_or_else(|e| panic!("映射 {} 失败：{e}", path.display()))
}

pub unsafe fn xstr(s: XStr) -> String {
    if s.ptr.is_null() || s.len == 0 {
        return String::new();
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(s.ptr, s.len)).into_owned()
}

pub struct PortView {
    pub key: String,
    pub iface: String,
    pub major: u32,
    pub fields: Vec<(String, String, usize, usize)>,
    pub chain: Vec<Fingerprint>,
}

pub unsafe fn ports(ptr: *const Port, len: usize) -> Vec<PortView> {
    if ptr.is_null() || len == 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(ptr, len)
        .iter()
        .map(|p| {
            let iface = &*p.iface;
            let fields = if iface.fields.is_null() || iface.len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(iface.fields, iface.len)
                    .iter()
                    .map(|f| (xstr(f.name), xstr(f.ty), f.offset, f.size))
                    .collect()
            };
            let chain = if iface.chain.is_null() || iface.len == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(iface.chain, iface.len).to_vec()
            };
            PortView {
                key: xstr(p.key),
                iface: xstr(iface.name),
                major: iface.major,
                fields,
                chain,
            }
        })
        .collect()
}

pub fn expected_chain(name: &str, major: u32, fields: &[(String, String, usize, usize)]) -> Vec<Fingerprint> {
    let mut h = x_abi::fp_start(name, major);
    fields
        .iter()
        .map(|(n, t, off, size)| {
            h = x_abi::fp_field(h, n, t, *off, *size);
            Fingerprint::from_u128(h)
        })
        .collect()
}

pub fn abi_fields(text: &str, iface: &str) -> Vec<(String, String, usize, usize)> {
    let u = unit(text);
    let found = u.ifaces.iter().find(|i| i.name == iface).expect(iface);
    found
        .abi_fields()
        .into_iter()
        .map(|f| (f.name, f.ty, f.offset, f.size))
        .collect()
}

pub unsafe fn header(img: &MappedImage) -> &'static StrandDesc {
    &*img.desc()
}

pub unsafe fn v5(img: &MappedImage) -> &'static x_abi::v5::Descriptor {
    &*img.desc().cast::<x_abi::v5::Descriptor>()
}

pub unsafe fn rows(img: &MappedImage) -> Vec<(u32, u32, String, String, usize, usize)> {
    let d = v5(img);
    if d.rows.is_null() || d.count == 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(d.rows, d.count)
        .iter()
        .map(|r| (r.kind, r.flags, xstr(r.key), xstr(r.value), r.a, r.b))
        .collect()
}

pub fn logs(rt: &Runtime) -> Vec<String> {
    rt.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Log { msg, .. } => Some(msg),
            _ => None,
        })
        .collect()
}

pub fn faults(rt: &Runtime) -> Vec<String> {
    rt.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Fault { detail, .. } => Some(detail),
            _ => None,
        })
        .collect()
}

pub fn removed_unmapped(rt: &Runtime) -> Vec<Option<bool>> {
    rt.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Removed { unmapped, .. } => Some(unmapped),
            _ => None,
        })
        .collect()
}

pub fn weave_ok(rt: &Runtime, path: &Path) -> x_runtime::StrandId {
    let id = rt.weave(path).unwrap_or_else(|e| panic!("织入 {} 失败：{e}", path.display()));
    id
}

pub fn assert_active(rt: &Runtime, id: x_runtime::StrandId) {
    assert_eq!(rt.state(id), Some(State::Active), "线 {id} 应已激活，事件 {:?}", rt.events());
}

pub fn xir_build_bin() -> PathBuf {
    let name = "xir-build.exe";
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        PathBuf::from(dir).join("debug").join(name)
    } else {
        repo().join("target").join("debug").join(name)
    }
}

pub fn example(rel: &str) -> String {
    std::fs::read_to_string(repo().join(rel)).unwrap()
}

// 避免未使用警告：IfaceDesc 只在 unsafe 读端口时用到。
#[allow(dead_code)]
fn _keep_iface(_: *const IfaceDesc) {}
