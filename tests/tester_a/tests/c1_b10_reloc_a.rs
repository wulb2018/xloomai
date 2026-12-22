//! C1 B10：大镜像重定位排序回归（需求单 036）。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_b10_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_large_strand(dir: &Path, tool_count: usize, body_len: usize) -> PathBuf {
    let mut src = String::from("/// 大镜像测试线。\nstrand Big @1 {\n");
    for i in 0..tool_count {
        let ch = (b'a' + (i % 26) as u8) as char;
        let payload: String = std::iter::repeat_n(ch, body_len).collect();
        src.push_str(&format!(
            "    /// 工具 {i}。\n    tool t{i}() -> String {{\n        return \"{i}:{payload}\"\n    }}\n"
        ));
    }
    src.push_str("}\n");
    let src_path = dir.join(format!("big_{tool_count}_{body_len}.x"));
    fs::write(&src_path, src).unwrap();

    let out_dir = dir.join(format!("out_{tool_count}_{body_len}"));
    let out = Command::new(x_bin())
        .arg("build")
        .arg(&src_path)
        .arg("--out")
        .arg(&out_dir)
        .output()
        .expect("run x build");
    assert_eq!(
        out.status.code(),
        Some(0),
        "x build (tools={tool_count}, len={body_len}) 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let xs = out_dir.join(format!("big_{tool_count}_{body_len}.Big.xs"));
    assert!(xs.exists(), "应生成镜像 {:?}", xs);
    xs
}

fn verify_weave_and_tools(xs: &Path, body_len: usize, sample_indices: &[usize]) {
    let rt = Runtime::new().expect("create runtime");
    let id = rt
        .weave(xs)
        .unwrap_or_else(|e| panic!("织入 {:?} 失败: {e}", xs));
    assert_eq!(rt.state(id), Some(State::Active));

    let tools = Tools::bind(&rt, id).expect("绑定工具说明失败");
    for &idx in sample_indices {
        let tool_name = format!("t{idx}");
        let res = tools
            .call(&tool_name, "{}", None)
            .unwrap_or_else(|e| panic!("调用 {tool_name} 失败: {e:?}"));
        let ch = (b'a' + (idx % 26) as u8) as char;
        let expected = format!(
            "{idx}:{}",
            std::iter::repeat_n(ch, body_len).collect::<String>()
        );
        match res {
            Response::Value(v) => {
                let actual = v
                    .as_str()
                    .unwrap_or_else(|| panic!("{tool_name} 返回不是字符串: {v:?}"));
                assert_eq!(actual, expected, "{tool_name} 返回内容不符");
            }
            Response::Draft(_) => panic!("{tool_name} 不应返回草稿"),
        }
    }

    rt.unweave(id);
}

/// 定位 PE64 镜像中 `.reloc` 数据目录在文件中的字节偏移与大小。
fn find_reloc_file_range(pe: &[u8]) -> (usize, usize) {
    let lfanew = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
    assert_eq!(&pe[lfanew..lfanew + 4], b"PE\0\0");
    let num_sections = u16::from_le_bytes(pe[lfanew + 6..lfanew + 8].try_into().unwrap()) as usize;
    let opt_size = u16::from_le_bytes(pe[lfanew + 20..lfanew + 22].try_into().unwrap()) as usize;
    let opt_off = lfanew + 24;
    // PE32+ DataDirectory starts at opt_off + 112; entry 5 is IMAGE_DIRECTORY_ENTRY_BASERELOC
    let reloc_dir = opt_off + 112 + 5 * 8;
    let reloc_rva = u32::from_le_bytes(pe[reloc_dir..reloc_dir + 4].try_into().unwrap());
    let reloc_size = u32::from_le_bytes(pe[reloc_dir + 4..reloc_dir + 8].try_into().unwrap()) as usize;
    assert!(reloc_rva != 0 && reloc_size >= 8, "镜像缺少基址重定位表");

    let sec_table = opt_off + opt_size;
    for i in 0..num_sections {
        let s = sec_table + i * 40;
        let virt_size = u32::from_le_bytes(pe[s + 8..s + 12].try_into().unwrap());
        let virt_addr = u32::from_le_bytes(pe[s + 12..s + 16].try_into().unwrap());
        let raw_size = u32::from_le_bytes(pe[s + 16..s + 20].try_into().unwrap());
        let raw_ptr = u32::from_le_bytes(pe[s + 20..s + 24].try_into().unwrap());
        let span = virt_size.max(raw_size);
        if reloc_rva >= virt_addr && reloc_rva < virt_addr + span {
            let file_off = raw_ptr as usize + (reloc_rva - virt_addr) as usize;
            return (file_off, reloc_size);
        }
    }
    panic!("未找到包含 .reloc RVA {reloc_rva:#x} 的节");
}

#[test]
fn c1_b10_large_image_relocation_order_and_validation() {
    let dir = temp_dir("main");

    // 1. 6 个工具，文字长度从 480 到 700 每隔 20 取一个（含以前失败的 640、660）
    for body_len in (480..=700).step_by(20) {
        let xs = build_large_strand(&dir, 6, body_len);
        verify_weave_and_tools(&xs, body_len, &[0, 3, 5]);
    }

    // 2. 30 个工具，每个返回 3000 字节文字
    let big_xs = build_large_strand(&dir, 30, 3000);
    verify_weave_and_tools(&big_xs, 3000, &[0, 7, 15, 29]);

    // 3. 篡改 .reloc：validate_image 必须拒绝
    let orig = fs::read(&big_xs).unwrap();
    x_link::validate_image(&orig).expect("原始大镜像应通过 validate_image");

    let (reloc_off, reloc_size) = find_reloc_file_range(&orig);

    // 3a. 把第一块里第一条非零重定位的类型改成 15
    let mut bad_type = orig.clone();
    let block0_size =
        u32::from_le_bytes(bad_type[reloc_off + 4..reloc_off + 8].try_into().unwrap()) as usize;
    assert!(block0_size >= 10 && block0_size <= reloc_size);
    let mut patched = false;
    let mut pos = reloc_off + 8;
    while pos + 2 <= reloc_off + block0_size {
        let entry = u16::from_le_bytes(bad_type[pos..pos + 2].try_into().unwrap());
        if (entry >> 12) == 10 {
            let mutated = (15u16 << 12) | (entry & 0x0FFF);
            bad_type[pos..pos + 2].copy_from_slice(&mutated.to_le_bytes());
            patched = true;
            break;
        }
        pos += 2;
    }
    assert!(patched, "第一块重定位里应至少有一条 DIR64(10) 记录");
    assert!(
        x_link::validate_image(&bad_type).is_err(),
        "重定位类型改为 15 后 validate_image 应拒绝"
    );

    // 3b. 把两块的页号改成一样
    assert!(
        block0_size + 8 <= reloc_size,
        "30 工具大镜像应至少有 2 个重定位页块"
    );
    let mut dup_page = orig.clone();
    let page0 = dup_page[reloc_off..reloc_off + 4].to_vec();
    let block1_off = reloc_off + block0_size;
    dup_page[block1_off..block1_off + 4].copy_from_slice(&page0);
    assert!(
        x_link::validate_image(&dup_page).is_err(),
        "两块重定位页号相同时 validate_image 应拒绝"
    );

    let _ = fs::remove_dir_all(&dir);
}
