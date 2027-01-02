//! 需求单 234 工具说明和镜像配对测试（tests/scope/234-tool-doc-codex.md TD1–TD9 与 234-tool-doc-claude.md TC1–TC5）。
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Change, Event, Runtime, State, ToolPairing};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_234_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path, extra: &[&str]) {
    let res = Command::new(bin_path("x"))
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .expect("run x build");
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

fn run_xhost(args: &[&str]) -> std::process::Output {
    Command::new(bin_path("xhost"))
        .args(args)
        .output()
        .expect("run xhost")
}

/// 纯 Rust SHA-256（小写十六进制），用于核对镜像里的 TOOL_DOC 摘要。
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for v in h {
        out.push_str(&format!("{v:08x}"));
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    haystack
        .windows(needle.len())
        .enumerate()
        .filter_map(|(i, w)| (w == needle).then_some(i))
        .collect()
}

/// 在镜像原始字节里定位 v6::TOOL_DOC Row（kind=19, flags=0, key.len=6, value.len=64, a=b=entry=apply=0）。
fn find_tool_doc_row_offset(bytes: &[u8]) -> Option<usize> {
    // x_abi::v5::Row layout on x86_64 (72 bytes):
    // 0..4: kind (u32 = 19)
    // 4..8: flags (u32 = 0)
    // 8..16: key.ptr (u64)
    // 16..24: key.len (u64 = 6)
    // 24..32: value.ptr (u64)
    // 32..40: value.len (u64 = 64)
    // 40..48: a (u64 = 0)
    // 48..56: b (u64 = 0)
    // 56..64: entry (u64 = 0)
    // 64..72: apply (u64 = 0)
    let row_size = std::mem::size_of::<x_abi::v5::Row>();
    assert_eq!(row_size, 72, "期望 x86_64 Row 为 72 字节");
    for off in (0..=bytes.len().saturating_sub(row_size)).step_by(8) {
        let kind = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        let flags = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
        let key_len = u64::from_le_bytes(bytes[off + 16..off + 24].try_into().unwrap());
        let val_len = u64::from_le_bytes(bytes[off + 32..off + 40].try_into().unwrap());
        let a = u64::from_le_bytes(bytes[off + 40..off + 48].try_into().unwrap());
        let b = u64::from_le_bytes(bytes[off + 48..off + 56].try_into().unwrap());
        let entry = u64::from_le_bytes(bytes[off + 56..off + 64].try_into().unwrap());
        let apply = u64::from_le_bytes(bytes[off + 64..off + 72].try_into().unwrap());
        if kind == x_abi::v6::TOOL_DOC
            && flags == 0
            && key_len == x_abi::v6::TOOL_DOC_KEY.len() as u64
            && val_len == 64
            && a == 0
            && b == 0
            && entry == 0
            && apply == 0
        {
            return Some(off);
        }
    }
    None
}

// ============================================================================
// TD1, TC1, TC2, TC4: 确定性构建、摘要唯一性、无工具线与 XIR 0.1
// ============================================================================

#[test]
fn r234_td1_tc1_tc2_tc4_deterministic_and_digest_presence() {
    let dir = temp_dir("td1");
    let counting = workspace_root()
        .join("runtime")
        .join("host")
        .join("demo")
        .join("counting.x");

    // TC1 & TC2: x build 两次，.xs 和 .tools.json 逐字节相同；摘要等于 .tools.json SHA-256
    let out1 = dir.join("build1");
    let out2 = dir.join("build2");
    build_x(&counting, &out1, &[]);
    build_x(&counting, &out2, &[]);

    let xs1 = fs::read(out1.join("counting.Counter.xs")).unwrap();
    let xs2 = fs::read(out2.join("counting.Counter.xs")).unwrap();
    let doc1 = fs::read(out1.join("counting.Counter.tools.json")).unwrap();
    let doc2 = fs::read(out2.join("counting.Counter.tools.json")).unwrap();
    assert_eq!(xs1, xs2, "TC2 同源码编译两次 .xs 应逐字节相同");
    assert_eq!(doc1, doc2, "TC2 同源码编译两次 .tools.json 应逐字节相同");

    let expected_hash = sha256_hex(&doc1);
    let hits = find_subslice(&xs1, expected_hash.as_bytes());
    assert_eq!(hits.len(), 1, "TD1/TC1 摘要应为小写 SHA-256 且在镜像中只出现一次");
    assert!(find_tool_doc_row_offset(&xs1).is_some(), "应存在 TOOL_DOC 表项");

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out1.join("counting.Counter.xs")).unwrap();
    assert_eq!(rt.image_info(id).unwrap().tool_pairing, ToolPairing::Verified);
    rt.unweave_all();

    // TD1: 直接调用 x_codegen::build_with_tools 与 x_codegen::build 比较（有工具、无工具、XIR 0.1）
    let prog = x_sema::load_program(&[counting.to_str().unwrap()]).unwrap();
    assert!(prog.report.diags.is_empty());
    let l02 = x_lower::lower_with(&prog, x_lower::Options { xir: x_xir::Version::V0_2, tests: false });
    let l01 = x_lower::lower_with(&prog, x_lower::Options { xir: x_xir::Version::V0_1, tests: false });
    let counter_v6 = l02.units.iter().find(|u| u.name == "counting.Counter").unwrap();
    let counter_v5 = l01.units.iter().find(|u| u.name == "counting.Counter").unwrap();

    // 有工具 + 传说明：两次逐字节相同
    let p_w1 = dir.join("w1.xs");
    let p_w2 = dir.join("w2.xs");
    x_codegen::build_with_tools(counter_v6, &p_w1, Some(&doc1)).unwrap();
    x_codegen::build_with_tools(counter_v6, &p_w2, Some(&doc1)).unwrap();
    assert_eq!(fs::read(&p_w1).unwrap(), fs::read(&p_w2).unwrap());

    // 不传说明：与 build 结果逐字节相同
    let p_n1 = dir.join("n1.xs");
    let p_n2 = dir.join("n2.xs");
    x_codegen::build_with_tools(counter_v6, &p_n1, None).unwrap();
    x_codegen::build(counter_v6, &p_n2).unwrap();
    assert_eq!(fs::read(&p_n1).unwrap(), fs::read(&p_n2).unwrap());
    assert!(find_tool_doc_row_offset(&fs::read(&p_n1).unwrap()).is_none());

    // XIR 0.1 传了说明：不记摘要，与 build 逐字节相同
    let p_v5_a = dir.join("v5a.xs");
    let p_v5_b = dir.join("v5b.xs");
    x_codegen::build_with_tools(counter_v5, &p_v5_a, Some(&doc1)).unwrap();
    x_codegen::build(counter_v5, &p_v5_b).unwrap();
    assert_eq!(fs::read(&p_v5_a).unwrap(), fs::read(&p_v5_b).unwrap());
    assert!(find_tool_doc_row_offset(&fs::read(&p_v5_a).unwrap()).is_none());

    // 无工具线传了说明：不记摘要，与 build 逐字节相同
    let notool_x = dir.join("notool.x");
    fs::write(&notool_x, "/// 无工具。\nstrand Bare @1 {\n    weave {\n        log(\"ok\")\n    }\n}\n").unwrap();
    let p_nt = x_sema::load_program(&[notool_x.to_str().unwrap()]).unwrap();
    let l_nt = x_lower::lower_with(&p_nt, x_lower::Options { xir: x_xir::Version::V0_2, tests: false });
    let bare_u = l_nt.units.iter().find(|u| u.name == "notool.Bare").unwrap();
    let p_nt1 = dir.join("nt1.xs");
    let p_nt2 = dir.join("nt2.xs");
    x_codegen::build_with_tools(bare_u, &p_nt1, Some(b"{\"dummy\":1}")).unwrap();
    x_codegen::build(bare_u, &p_nt2).unwrap();
    assert_eq!(fs::read(&p_nt1).unwrap(), fs::read(&p_nt2).unwrap());
    assert!(find_tool_doc_row_offset(&fs::read(&p_nt1).unwrap()).is_none());

    // TC4: x build 无工具线和 --xir 0.1 照常可用
    let out_v5 = dir.join("build_v5");
    build_x(&counting, &out_v5, &["--xir", "0.1"]);
    assert!(find_tool_doc_row_offset(&fs::read(out_v5.join("counting.Counter.xs")).unwrap()).is_none());
    let rt2 = Runtime::new().unwrap();
    let id_nt = rt2.weave(&p_nt1).unwrap();
    assert_eq!(rt2.image_info(id_nt).unwrap().tool_pairing, ToolPairing::NoTools);
    let id_v5 = rt2.weave(&out_v5.join("counting.Counter.xs")).unwrap();
    assert_eq!(rt2.image_info(id_v5).unwrap().tool_pairing, ToolPairing::Unrecorded);
    assert!(Tools::bind(&rt2, id_v5).is_ok());
    rt2.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// TD2, TD3, TD4, TD5, TC3: 五种状态、各种修改/缺失与原生/跨线调用不受影响
// ============================================================================

#[test]
fn r234_td2_td3_td4_td5_tc3_states_mutations_missing_and_native_calls() {
    let dir = temp_dir("td2_5");
    let counting = workspace_root()
        .join("runtime")
        .join("host")
        .join("demo")
        .join("counting.x");

    let out = dir.join("v6");
    build_x(&counting, &out, &[]);
    let orig_xs = out.join("counting.Counter.xs");
    let orig_doc_path = out.join("counting.Counter.tools.json");
    let orig_doc = fs::read_to_string(&orig_doc_path).unwrap();
    let bumper_xs = out.join("counting.Bumper.xs");
    let bumper_doc = out.join("counting.Bumper.tools.json");

    // 准备一个不带摘要的 v6 镜像（x_codegen::build）
    let prog = x_sema::load_program(&[counting.to_str().unwrap()]).unwrap();
    let l02 = x_lower::lower_with(&prog, x_lower::Options { xir: x_xir::Version::V0_2, tests: false });
    let counter_u = l02.units.iter().find(|u| u.name == "counting.Counter").unwrap();
    let unrec_dir = dir.join("unrecorded");
    fs::create_dir_all(&unrec_dir).unwrap();
    let unrec_xs = unrec_dir.join("counting.Counter.xs");
    x_codegen::build(counter_u, &unrec_xs).unwrap();
    fs::write(unrec_dir.join("counting.Counter.tools.json"), &orig_doc).unwrap();

    // TD2: Unrecorded 能 Tools::bind
    {
        let rt = Runtime::new().unwrap();
        let id = rt.weave(&unrec_xs).unwrap();
        let info = rt.image_info(id).unwrap();
        assert_eq!(info.tool_pairing, ToolPairing::Unrecorded);
        assert!(info.tool_document.is_some());
        assert!(info.tool_document_error().is_none());
        assert!(Tools::bind(&rt, id).is_ok());
        rt.unweave_all();
    }

    // TD3: 6 种字节变异 -> 全部 Mismatched 且 tool_document 为空
    let mut one_char = orig_doc.clone();
    one_char = one_char.replacen("Counter", "CounteR", 1);
    let crlf = orig_doc.replace('\n', "\r\n");
    let no_trail_nl = orig_doc.trim_end_matches(&['\r', '\n'][..]).to_string();
    let mut eff_val: Value = serde_json::from_str(&orig_doc).unwrap();
    eff_val["tools"][0]["effects"] = serde_json::json!(["fire"]);
    let eff_only = format!("{}\n", serde_json::to_string_pretty(&eff_val).unwrap());
    let mut with_bom = vec![0xEFu8, 0xBB, 0xBF];
    with_bom.extend_from_slice(orig_doc.as_bytes());
    let non_utf8: Vec<u8> = vec![0xFF, 0xFE, 0x80, 0x81];

    let td3_cases: Vec<(&str, Vec<u8>)> = vec![
        ("one_char", one_char.into_bytes()),
        ("crlf", crlf.into_bytes()),
        ("no_trail_nl", no_trail_nl.into_bytes()),
        ("effects_only", eff_only.into_bytes()),
        ("utf8_bom", with_bom),
        ("non_utf8", non_utf8),
    ];

    for (label, bad_bytes) in td3_cases {
        let sub = dir.join(format!("td3_{label}"));
        fs::create_dir_all(&sub).unwrap();
        let xs = sub.join("counting.Counter.xs");
        let doc = sub.join("counting.Counter.tools.json");
        fs::copy(&orig_xs, &xs).unwrap();
        fs::write(&doc, &bad_bytes).unwrap();

        let rt = Runtime::new().unwrap();
        let id = rt.weave(&xs).unwrap();
        assert_eq!(rt.state(id), Some(State::Active), "TD3 {label} 线应照常织入");
        let info = rt.image_info(id).unwrap();
        assert_eq!(info.tool_pairing, ToolPairing::Mismatched, "TD3 {label} 应为 Mismatched");
        assert!(info.tool_document.is_none(), "TD3 {label} tool_document 应为空");
        let err = info.tool_document_error().expect("应有错误原因");
        assert!(
            err.contains("are not from the same build; run `x build` again"),
            "TD2/TD3 {label} 错误文案不对: {err}"
        );
        assert!(Tools::bind(&rt, id).is_err(), "TD3 {label} Tools::bind 应拒绝");
        rt.unweave_all();
    }

    // TC3: 只改工具文档注释与参数范围后重编译，把新 .tools.json 放到旧镜像旁 -> Mismatched
    let tc3_v1 = dir.join("tc3_v1");
    let tc3_v2 = dir.join("tc3_v2");
    let tc3_src = dir.join("tc3.x");
    fs::write(
        &tc3_src,
        "/// 线。\nstrand Echo @1 {\n    /// 说明一。\n    /// n: 数字\n    tool go(n: I64 in 1..=10) -> I64 {\n        return n\n    }\n}\n",
    )
    .unwrap();
    build_x(&tc3_src, &tc3_v1, &[]);
    fs::write(
        &tc3_src,
        "/// 线。\nstrand Echo @1 {\n    /// 说明二。\n    /// n: 数字改了\n    tool go(n: I64 in 1..=20) -> I64 {\n        return n\n    }\n}\n",
    )
    .unwrap();
    build_x(&tc3_src, &tc3_v2, &[]);
    let tc3_mix = dir.join("tc3_mix");
    fs::create_dir_all(&tc3_mix).unwrap();
    fs::copy(tc3_v1.join("tc3.Echo.xs"), tc3_mix.join("tc3.Echo.xs")).unwrap();
    fs::copy(tc3_v2.join("tc3.Echo.tools.json"), tc3_mix.join("tc3.Echo.tools.json")).unwrap();
    {
        let rt = Runtime::new().unwrap();
        let id = rt.weave(&tc3_mix.join("tc3.Echo.xs")).unwrap();
        assert_eq!(rt.state(id), Some(State::Active));
        assert_eq!(rt.image_info(id).unwrap().tool_pairing, ToolPairing::Mismatched);
        rt.unweave_all();
    }
    let tc3_call = run_xhost(&[
        tc3_mix.join("tc3.Echo.xs").to_str().unwrap(),
        "--call-json",
        "1.go={\"n\":5}",
    ]);
    assert_ne!(tc3_call.status.code(), Some(0), "TC3 --call-json 应非 0 退出");
    let tc3_list = run_xhost(&[tc3_mix.join("tc3.Echo.xs").to_str().unwrap(), "--tools-json"]);
    assert_ne!(tc3_list.status.code(), Some(0), "TC3 --tools-json 应非 0 退出");

    // TD4: Missing 的几种来由：无文件、同名目录、无读权限(unix)、无摘要且非 UTF-8
    {
        // 1. 无文件
        let sub = dir.join("td4_absent");
        fs::create_dir_all(&sub).unwrap();
        let xs = sub.join("counting.Counter.xs");
        fs::copy(&orig_xs, &xs).unwrap();
        let rt = Runtime::new().unwrap();
        let id = rt.weave(&xs).unwrap();
        assert_eq!(rt.state(id), Some(State::Active));
        let info = rt.image_info(id).unwrap();
        assert_eq!(info.tool_pairing, ToolPairing::Missing);
        assert!(info.tool_document_error().unwrap().contains("counting.Counter.tools.json"));
        rt.unweave_all();

        // 2. 同名目录
        let sub_dir = dir.join("td4_isdir");
        fs::create_dir_all(sub_dir.join("counting.Counter.tools.json")).unwrap();
        let xs2 = sub_dir.join("counting.Counter.xs");
        fs::copy(&orig_xs, &xs2).unwrap();
        let rt2 = Runtime::new().unwrap();
        let id2 = rt2.weave(&xs2).unwrap();
        assert_eq!(rt2.state(id2), Some(State::Active));
        assert_eq!(rt2.image_info(id2).unwrap().tool_pairing, ToolPairing::Missing);
        rt2.unweave_all();

        // 3. 无摘要且非 UTF-8
        let sub_nonutf8 = dir.join("td4_unrec_nonutf8");
        fs::create_dir_all(&sub_nonutf8).unwrap();
        let xs3 = sub_nonutf8.join("counting.Counter.xs");
        fs::copy(&unrec_xs, &xs3).unwrap();
        fs::write(sub_nonutf8.join("counting.Counter.tools.json"), &[0xFFu8, 0xFE, 0xFD]).unwrap();
        let rt3 = Runtime::new().unwrap();
        let id3 = rt3.weave(&xs3).unwrap();
        assert_eq!(rt3.state(id3), Some(State::Active));
        assert_eq!(rt3.image_info(id3).unwrap().tool_pairing, ToolPairing::Missing);
        rt3.unweave_all();

        // 4. Unix 下无读权限（非 root 时生效）
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let sub_perm = dir.join("td4_noperm");
            fs::create_dir_all(&sub_perm).unwrap();
            let xs4 = sub_perm.join("counting.Counter.xs");
            let doc4 = sub_perm.join("counting.Counter.tools.json");
            fs::copy(&orig_xs, &xs4).unwrap();
            fs::write(&doc4, &orig_doc).unwrap();
            fs::set_permissions(&doc4, fs::Permissions::from_mode(0o000)).unwrap();
            // 若当前是 root，fs::read 仍能读；只在非 root（fs::read 确实失败）时断言 Missing
            if fs::read(&doc4).is_err() {
                let rt4 = Runtime::new().unwrap();
                let id4 = rt4.weave(&xs4).unwrap();
                assert_eq!(rt4.state(id4), Some(State::Active));
                assert_eq!(rt4.image_info(id4).unwrap().tool_pairing, ToolPairing::Missing);
                rt4.unweave_all();
            }
            let _ = fs::set_permissions(&doc4, fs::Permissions::from_mode(0o644));
        }
    }

    // TD5: Mismatched、Missing 时原生 --call 与跨线接口调用（Bumper 调用 Counter）照常成功
    for (label, put_bad_doc) in [("mismatched", true), ("missing", false)] {
        let sub = dir.join(format!("td5_{label}"));
        fs::create_dir_all(&sub).unwrap();
        let c = sub.join("counting.Counter.xs");
        let b = sub.join("counting.Bumper.xs");
        fs::copy(&orig_xs, &c).unwrap();
        fs::copy(&bumper_xs, &b).unwrap();
        fs::copy(&bumper_doc, sub.join("counting.Bumper.tools.json")).unwrap();
        if put_bad_doc {
            fs::write(sub.join("counting.Counter.tools.json"), "tampered").unwrap();
        }
        // 原生 --call 调 Counter.get，同时 Bumper 用 --call-json 跨线调用 Counter 接口
        let out_native = run_xhost(&[
            c.to_str().unwrap(),
            b.to_str().unwrap(),
            "--call",
            "1.get",
        ]);
        assert_eq!(
            out_native.status.code(),
            Some(0),
            "TD5 {label} 原生 --call 应成功: stderr={}",
            String::from_utf8_lossy(&out_native.stderr)
        );
        let out_cross = run_xhost(&[
            c.to_str().unwrap(),
            b.to_str().unwrap(),
            "--call-json",
            "2.bump={\"by\":5}",
        ]);
        assert_eq!(
            out_cross.status.code(),
            Some(0),
            "TD5 {label} 别的线通过接口调用 Counter 应成功: stderr={}",
            String::from_utf8_lossy(&out_cross.stderr)
        );
        assert!(String::from_utf8_lossy(&out_cross.stdout).contains("1005"));
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// TD6, TD7, TD8: 换线/回滚/磁盘改写、插件 insert、xhost --control 与 Unrecorded 提示去重
// ============================================================================

#[test]
fn r234_td6_td7_td8_reweave_plugins_control_and_unrecorded_notice() {
    let dir = temp_dir("td6_8");
    let counting = workspace_root()
        .join("runtime")
        .join("host")
        .join("demo")
        .join("counting.x");

    let v1_dir = dir.join("v1");
    let v2_ok_dir = dir.join("v2_ok");
    let v2_bad_dir = dir.join("v2_bad");
    build_x(&counting, &v1_dir, &[]);
    build_x(&counting, &v2_ok_dir, &[]);
    build_x(&counting, &v2_bad_dir, &[]);
    // 破坏 v2_bad 的 Counter.tools.json
    fs::write(v2_bad_dir.join("counting.Counter.tools.json"), "bad-doc\n").unwrap();

    // 构建一个织入必失败的 Counter（测回滚）
    let bad_weave_src = dir.join("counting.x");
    fs::write(
        &bad_weave_src,
        r#"/// 必失败版本。
strand Counter @2 {
    /// 获取。
    tool get() -> I64 {
        return 0
    }
    weave {
        fail("weave boom")
    }
}
"#,
    )
    .unwrap();
    let v_fail_dir = dir.join("v_fail");
    build_x(&bad_weave_src, &v_fail_dir, &[]);

    // --- TD6a: 事务换线 Runtime::reweave、Runtime::update、回滚、织入后改磁盘 ---
    {
        let work_v1 = dir.join("work_v1");
        fs::create_dir_all(&work_v1).unwrap();
        fs::copy(v1_dir.join("counting.Counter.xs"), work_v1.join("counting.Counter.xs")).unwrap();
        fs::copy(
            v1_dir.join("counting.Counter.tools.json"),
            work_v1.join("counting.Counter.tools.json"),
        )
        .unwrap();

        let rt = Runtime::new().unwrap();
        let id1 = rt.weave(&work_v1.join("counting.Counter.xs")).unwrap();
        assert_eq!(rt.image_info(id1).unwrap().tool_pairing, ToolPairing::Verified);

        // 织入后改磁盘文件不影响已织入的线
        fs::write(work_v1.join("counting.Counter.tools.json"), "changed-after-weave").unwrap();
        assert_eq!(rt.image_info(id1).unwrap().tool_pairing, ToolPairing::Verified);
        assert!(Tools::bind(&rt, id1).is_ok());

        // 换线失败回滚：旧版本状态和说明不变
        let fail_img = v_fail_dir.join("counting.Counter.xs");
        let fail_res = rt.reweave(id1, &fail_img);
        assert!(fail_res.is_err(), "TD6 织入失败的换线应报错回滚");
        let cur_after_rb = rt.current(id1).unwrap();
        assert_eq!(rt.image_info(cur_after_rb).unwrap().tool_pairing, ToolPairing::Verified);
        assert!(Tools::bind(&rt, cur_after_rb).is_ok());

        // 事务换线到 Mismatched：换线成功，但不沿用旧说明
        let bad_img = v2_bad_dir.join("counting.Counter.xs");
        let id_bad = rt
            .transaction(&[Change::Replace(cur_after_rb, &bad_img)])
            .unwrap()[0];
        assert_eq!(rt.state(id_bad), Some(State::Active));
        assert_eq!(rt.image_info(id_bad).unwrap().tool_pairing, ToolPairing::Mismatched);
        assert!(rt.image_info(id_bad).unwrap().tool_document.is_none());
        assert!(Tools::bind(&rt, id_bad).is_err());

        // Runtime::update 到 Verified：恢复可用
        let id_ok = rt.update(&[v2_ok_dir.join("counting.Counter.xs")]).unwrap()[0];
        assert_eq!(rt.image_info(id_ok).unwrap().tool_pairing, ToolPairing::Verified);
        assert!(Tools::bind(&rt, id_ok).is_ok());

        // Runtime::update 到 Mismatched：再次禁用模型工具
        let id_bad2 = rt.update(&[v2_bad_dir.join("counting.Counter.xs")]).unwrap()[0];
        assert_eq!(rt.image_info(id_bad2).unwrap().tool_pairing, ToolPairing::Mismatched);
        assert!(Tools::bind(&rt, id_bad2).is_err());
        rt.unweave_all();
    }

    // --- TD6b: 线换掉自己（self-replace） ---
    {
        let self_src = dir.join("selfup.x");
        fs::write(
            &self_src,
            r#"use std.upgrade

/// 自己换自己。
strand SelfUp @1 {
    /// 读版本。
    tool ver() -> I64 {
        return 1
    }
    /// 换掉自己。
    tool do_upgrade(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            replace self with path
        }
    }
}
"#,
        )
        .unwrap();
        let su_v1 = dir.join("su_v1");
        let su_v2_bad = dir.join("su_v2_bad");
        build_x(&self_src, &su_v1, &[]);
        build_x(&self_src, &su_v2_bad, &[]);
        fs::write(su_v2_bad.join("selfup.SelfUp.tools.json"), "mismatched!").unwrap();

        let mut rt = Runtime::new().unwrap();
        rt.allow_reweave(&su_v2_bad).unwrap();
        let id = rt.weave(&su_v1.join("selfup.SelfUp.xs")).unwrap();
        {
            let tools = Tools::bind(&rt, id).unwrap();
            let arg = serde_json::json!({ "path": "selfup.SelfUp.xs" }).to_string();
            let r = tools.call("do_upgrade", &arg, Some(Duration::from_secs(5))).unwrap();
            let v = match r {
                Response::Value(v) => v,
                Response::Draft(_) => panic!("unexpected draft"),
            };
            assert!(v.get("ok").is_some(), "self-replace 登记应成功: {v}");
        }
        // 等待换线完成
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut new_id = id;
        while std::time::Instant::now() < deadline {
            let _ = rt.settle();
            if let Some(cur) = rt.current(id) {
                if cur != id {
                    new_id = cur;
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_ne!(new_id, id, "TD6 线应完成自换");
        assert_eq!(rt.image_info(new_id).unwrap().tool_pairing, ToolPairing::Mismatched);
        assert!(Tools::bind(&rt, new_id).is_err());
        rt.unweave_all();
    }

    // --- TD7: 装插件 insert（相同与不相同），不相同只禁用插件的工具，主机工具照常可用 ---
    {
        let plug_pkg = dir.join("plug_pkg");
        fs::create_dir_all(&plug_pkg).unwrap();
        fs::write(plug_pkg.join("x.pack"), "pack plug234 @1.0.0\n").unwrap();
        fs::write(
            plug_pkg.join("main.x"),
            r#"use std.upgrade

/// 宿主应用。
strand HostApp @1 {
    /// 装插件。
    tool load(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            insert path
        }
    }
    /// 宿主工具。
    tool ping() -> I64 {
        return 42
    }
}

/// 插件线。
strand Ext @1 {
    /// 插件工具。
    tool hello() -> String {
        return "hi"
    }
}
"#,
        )
        .unwrap();
        let p_ok = dir.join("plug_ok");
        let p_bad = dir.join("plug_bad");
        build_x(&plug_pkg, &p_ok, &[]);
        build_x(&plug_pkg, &p_bad, &[]);
        fs::write(p_bad.join("plug234.Ext.tools.json"), "bad-plugin-doc").unwrap();

        // 1. 相同插件
        let rt = Runtime::new().unwrap();
        rt.allow_insert("plug234.HostApp", &p_ok).unwrap();
        let hid = rt.weave(&p_ok.join("plug234.HostApp.xs")).unwrap();
        let htools = Tools::bind(&rt, hid).unwrap();
        let arg_ok = serde_json::json!({ "path": "plug234.Ext.xs" }).to_string();
        let r_ok = match htools.call("load", &arg_ok, Some(Duration::from_secs(5))).unwrap() {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("unexpected draft"),
        };
        assert!(r_ok.get("ok").is_some(), "TD7 正常插件应装上: {r_ok}");
        let ext_id = rt
            .events()
            .into_iter()
            .find_map(|e| match e {
                Event::Inserted { id, name } if name == "plug234.Ext" => Some(id),
                _ => None,
            })
            .expect("Ext 应已织入");
        assert_eq!(rt.image_info(ext_id).unwrap().tool_pairing, ToolPairing::Verified);
        assert!(Tools::bind(&rt, ext_id).is_ok());
        drop(htools);
        rt.unweave_all();

        // 2. 不相同插件：照样装上，只有插件工具不能用，宿主 ping 照常用
        let rt2 = Runtime::new().unwrap();
        rt2.allow_insert("plug234.HostApp", &p_bad).unwrap();
        let hid2 = rt2.weave(&p_ok.join("plug234.HostApp.xs")).unwrap();
        let htools2 = Tools::bind(&rt2, hid2).unwrap();
        let arg_bad = serde_json::json!({ "path": "plug234.Ext.xs" }).to_string();
        let r_bad = match htools2.call("load", &arg_bad, Some(Duration::from_secs(5))).unwrap() {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("unexpected draft"),
        };
        assert!(r_bad.get("ok").is_some(), "TD7 说明不相同的插件也应装得上: {r_bad}");
        let ext_id2 = rt2
            .events()
            .into_iter()
            .find_map(|e| match e {
                Event::Inserted { id, name } if name == "plug234.Ext" => Some(id),
                _ => None,
            })
            .expect("Mismatched Ext 也应已织入");
        assert_eq!(rt2.image_info(ext_id2).unwrap().tool_pairing, ToolPairing::Mismatched);
        assert!(Tools::bind(&rt2, ext_id2).is_err(), "TD7 Mismatched 插件工具应不可用");
        let ping = match htools2.call("ping", "{}", Some(Duration::from_secs(5))).unwrap() {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("unexpected draft"),
        };
        assert_eq!(ping, Value::from(42), "TD7 宿主工具应照常可用");
        drop(htools2);
        rt2.unweave_all();
    }

    // --- TD6c & TD8: xhost --control 的 replace / call / tools，以及 Unrecorded 提示去重 ---
    {
        let mut child = Command::new(bin_path("xhost"))
            .args([
                "--control",
                v1_dir.join("counting.Counter.xs").to_str().unwrap(),
                v1_dir.join("counting.Bumper.xs").to_str().unwrap(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn xhost --control");
        let mut stdin = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut stderr_pipe = child.stderr.take().unwrap();

        // 等待 ready 事件
        {
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).unwrap();
                if n == 0 {
                    let mut err_s = String::new();
                    let _ = std::io::Read::read_to_string(&mut stderr_pipe, &mut err_s);
                    panic!("xhost --control 等待 ready 时提前关闭 stdout; stderr={err_s}");
                }
                let v: Value = serde_json::from_str(&line).unwrap();
                if v.get("event").and_then(Value::as_str) == Some("ready") {
                    break;
                }
            }
        }

        let send_and_wait_reply = |stdin: &mut std::process::ChildStdin,
                                   reader: &mut BufReader<std::process::ChildStdout>,
                                   req: &str,
                                   want_id: i64|
         -> Value {
            writeln!(stdin, "{req}").unwrap();
            stdin.flush().unwrap();
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).unwrap();
                assert!(n > 0, "xhost --control 提前关闭 stdout (等待 id={want_id})");
                let v: Value = serde_json::from_str(&line).unwrap();
                if v.get("id") == Some(&Value::from(want_id)) {
                    return v;
                }
            }
        };

        // 1. 初始 tools 有 2 根线
        let r1 = send_and_wait_reply(&mut stdin, &mut reader, r#"{"id":1,"op":"tools"}"#, 1);
        let strands1 = r1["ok"]["strands"]
            .as_array()
            .or_else(|| r1["strands"].as_array())
            .unwrap_or_else(|| panic!("tools 响应缺少 strands: {r1}"));
        assert_eq!(strands1.len(), 2, "初始应列出 2 根线: {r1}");

        // 2. replace -> v2_bad (Mismatched)
        let rep_cmd = serde_json::json!({
            "id": 2,
            "op": "replace",
            "images": [v2_bad_dir.join("counting.Counter.xs").to_str().unwrap()],
        })
        .to_string();
        let r2 = send_and_wait_reply(&mut stdin, &mut reader, &rep_cmd, 2);
        assert!(r2.get("ok").is_some(), "TD6 --control replace 应成功: {r2}");

        // 3. tools 跳过 Counter，只剩 Bumper
        let r3 = send_and_wait_reply(&mut stdin, &mut reader, r#"{"id":3,"op":"tools"}"#, 3);
        let strands3 = r3["ok"]["strands"]
            .as_array()
            .or_else(|| r3["strands"].as_array())
            .unwrap_or_else(|| panic!("tools 响应缺少 strands: {r3}"));
        assert_eq!(strands3.len(), 1, "TD8 --control tools 应跳过 Mismatched Counter: {r3}");
        assert_eq!(strands3[0]["strand"], "counting.Bumper");

        // 4. call Counter 报错并带原因
        let r4 = send_and_wait_reply(
            &mut stdin,
            &mut reader,
            r#"{"id":4,"op":"call","strand":"counting.Counter","tool":"get","args":{}}"#,
            4,
        );
        let err4 = r4["error"].as_str().unwrap_or("");
        assert!(
            err4.contains("are not from the same build"),
            "TD8 --control call 应在 error 里写出原因: {r4}"
        );

        let _ = writeln!(stdin, r#"{{"id":5,"op":"stop"}}"#);
        let _ = stdin.flush();
        drop(stdin);
        let _ = child.wait();
    }

    // TD8: Unrecorded 在 xhost --call-json 多次调用时 stderr 只提示一次；--control 不提示
    {
        let v5_dir = dir.join("v5_unrec");
        build_x(&counting, &v5_dir, &["--xir", "0.1"]);
        let c5 = v5_dir.join("counting.Counter.xs");

        let out_multi = run_xhost(&[
            c5.to_str().unwrap(),
            "--call-json",
            "1.get={}",
            "--call-json",
            "1.get={}",
        ]);
        assert_eq!(out_multi.status.code(), Some(0));
        let err = String::from_utf8_lossy(&out_multi.stderr);
        let count = err.matches("has no digest of its tool description").count();
        assert_eq!(count, 1, "TD8 同一个 Unrecorded 镜像一次运行只应提示一次: stderr={err}");

        // --control 暂不提示
        let mut child = Command::new(bin_path("xhost"))
            .args(["--control", c5.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        {
            let mut stdin = child.stdin.take().unwrap();
            writeln!(stdin, r#"{{"id":1,"op":"tools"}}"#).unwrap();
            writeln!(stdin, r#"{{"id":2,"op":"call","strand":"counting.Counter","tool":"get","args":{{}}}}"#).unwrap();
            writeln!(stdin, r#"{{"id":3,"op":"stop"}}"#).unwrap();
            stdin.flush().unwrap();
        }
        let ctrl_out = child.wait_with_output().unwrap();
        let ctrl_err = String::from_utf8_lossy(&ctrl_out.stderr);
        assert!(
            !ctrl_err.contains("has no digest of its tool description"),
            "TD8 --control 暂不提示 Unrecorded: stderr={ctrl_err}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// TD9: 篡改镜像里的 TOOL_DOC 表项（7 种非法形式）与旧镜像兼容
// ============================================================================

#[test]
fn r234_td9_corrupted_tool_doc_rows_rejected() {
    let dir = temp_dir("td9");

    // 构造一个带可选依赖（用于放第二份 TOOL_DOC）的线和一个单工具线（用于造“无工具却有 TOOL_DOC”）
    let src = dir.join("td9.x");
    fs::write(
        &src,
        r#"/// 占位接口。
interface Dummy @1 {
    /// 空操作。
    fn ping() -> I64
}

/// 两个工具且带 NEED 行的线。
strand TwoTools @1 {
    need opt: Dummy@1 optional

    /// 一号工具。
    tool first() -> I64 {
        return 1
    }
    /// 二号工具。
    tool second() -> I64 {
        return 2
    }
}

/// 单个工具的线。
strand OneTool @1 {
    /// 唯一工具。
    tool only() -> I64 {
        return 3
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out, &[]);

    let two_xs = fs::read(out.join("td9.TwoTools.xs")).unwrap();
    let two_doc = fs::read(out.join("td9.TwoTools.tools.json")).unwrap();
    let two_hash = sha256_hex(&two_doc);
    let two_hash_off = find_subslice(&two_xs, two_hash.as_bytes())[0];
    let two_row_off = find_tool_doc_row_offset(&two_xs).expect("find TOOL_DOC row");

    let one_xs = fs::read(out.join("td9.OneTool.xs")).unwrap();
    let one_doc = fs::read(out.join("td9.OneTool.tools.json")).unwrap();

    let assert_weave_rejected = |label: &str, patched: &[u8], doc: &[u8]| {
        let sub = dir.join(format!("case_{label}"));
        fs::create_dir_all(&sub).unwrap();
        let p_xs = sub.join("img.xs");
        let p_doc = sub.join("img.tools.json");
        fs::write(&p_xs, patched).unwrap();
        fs::write(&p_doc, doc).unwrap();
        let rt = Runtime::new().unwrap();
        let res = rt.weave(&p_xs);
        assert!(res.is_err(), "TD9 {label} 应拒绝织入，实际成功");
        let msg = res.unwrap_err();
        assert!(
            msg.contains("digest") && msg.contains("tool description"),
            "TD9 {label} 错误应说明是工具说明的摘要有问题: {msg}"
        );
    };

    // 1. 摘要含大写字母
    let mut upper = two_xs.clone();
    let letter_idx = two_hash
        .bytes()
        .position(|c| matches!(c, b'a'..=b'f'))
        .expect("sha256 has hex letter");
    upper[two_hash_off + letter_idx] = upper[two_hash_off + letter_idx].to_ascii_uppercase();
    assert_weave_rejected("uppercase_hex", &upper, &two_doc);

    // 2. 摘要含非十六进制字符
    let mut bad_char = two_xs.clone();
    bad_char[two_hash_off] = b'g';
    assert_weave_rejected("non_hex_char", &bad_char, &two_doc);

    // 3. 长度不对（value.len 改成 63）
    let mut bad_len = two_xs.clone();
    bad_len[two_row_off + 32..two_row_off + 40].copy_from_slice(&63u64.to_le_bytes());
    assert_weave_rejected("wrong_len", &bad_len, &two_doc);

    // 4. key 不是 "sha256"
    let mut bad_key = two_xs.clone();
    let key_hits = find_subslice(&bad_key, b"sha256");
    assert!(!key_hits.is_empty());
    for hit in key_hits {
        bad_key[hit + 5] = b'5';
    }
    assert_weave_rejected("wrong_key", &bad_key, &two_doc);

    // 5. 保留字段不是零（flags=1、a=1、b=1 各测一次）
    for (name, field_off, val_bytes) in [
        ("nonzero_flags", 4usize, 1u32.to_le_bytes().to_vec()),
        ("nonzero_a", 40usize, 1u64.to_le_bytes().to_vec()),
        ("nonzero_b", 48usize, 1u64.to_le_bytes().to_vec()),
    ] {
        let mut p = two_xs.clone();
        p[two_row_off + field_off..two_row_off + field_off + val_bytes.len()]
            .copy_from_slice(&val_bytes);
        assert_weave_rejected(name, &p, &two_doc);
    }

    // 6. 两项 TOOL_DOC（把 TwoTools 里只有 key/value 重定位、entry/apply 为 0 的 NEED 行替换成 TOOL_DOC 行副本）
    let row_size = std::mem::size_of::<x_abi::v5::Row>();
    let mut dup = two_xs.clone();
    let mut need_row_off = None;
    for off in (0..=dup.len() - row_size).step_by(8) {
        let kind = u32::from_le_bytes(dup[off..off + 4].try_into().unwrap());
        let key_len = u64::from_le_bytes(dup[off + 16..off + 24].try_into().unwrap());
        let val_len = u64::from_le_bytes(dup[off + 32..off + 40].try_into().unwrap());
        let entry = u64::from_le_bytes(dup[off + 56..off + 64].try_into().unwrap());
        let apply = u64::from_le_bytes(dup[off + 64..off + 72].try_into().unwrap());
        if kind == x_abi::v5::NEED && key_len == 3 && val_len > 0 && entry == 0 && apply == 0 {
            need_row_off = Some(off);
            break;
        }
    }
    let nr_off = need_row_off.expect("TwoTools 应找到 NEED 表项");
    let td_row_bytes = two_xs[two_row_off..two_row_off + row_size].to_vec();
    dup[nr_off..nr_off + row_size].copy_from_slice(&td_row_bytes);
    assert_weave_rejected("duplicate_tool_doc", &dup, &two_doc);

    // 7. 没有工具却有 TOOL_DOC（把 OneTool 唯一的 TOOL 行 kind 改为 v6::MIGRATE 以保留其 key/value/entry 重定位且清空 tools）
    let mut no_tools_with_doc = one_xs.clone();
    let mut one_tool_off = None;
    for off in (0..=no_tools_with_doc.len() - row_size).step_by(8) {
        let kind = u32::from_le_bytes(no_tools_with_doc[off..off + 4].try_into().unwrap());
        let key_len = u64::from_le_bytes(no_tools_with_doc[off + 16..off + 24].try_into().unwrap());
        let a = u64::from_le_bytes(no_tools_with_doc[off + 40..off + 48].try_into().unwrap());
        let b = u64::from_le_bytes(no_tools_with_doc[off + 48..off + 56].try_into().unwrap());
        if kind == x_abi::v5::TOOL && key_len == 4 && a == 0 && b == 0 {
            one_tool_off = Some(off);
            break;
        }
    }
    let ot_off = one_tool_off.expect("find OneTool TOOL row");
    no_tools_with_doc[ot_off..ot_off + 4].copy_from_slice(&x_abi::v6::MIGRATE.to_le_bytes());
    no_tools_with_doc[ot_off + 4..ot_off + 8].copy_from_slice(&0u32.to_le_bytes());
    assert_weave_rejected("tool_doc_without_tools", &no_tools_with_doc, &one_doc);

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// TC5: 带空格和汉字的目录运行 x run 和 x test
// ============================================================================

#[test]
fn r234_tc5_spaces_and_chinese_dir_run_and_test() {
    let dir = temp_dir("tc5");
    let pkg = dir.join("测试 路径 234");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack cn234 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 演示线。
strand Greeter @1 {
    /// 问候。
    /// name: 名字
    tool hi(name: String) -> String {
        return "你好,\{name}"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("main_test.x"),
        r#"test "中文目录测试" {
    const g = weave Greeter
    expect g.hi("世界") == "你好,世界"
}
"#,
    )
    .unwrap();

    let x = bin_path("x");
    let run_out = Command::new(&x)
        .args(["run", pkg.to_str().unwrap(), "hi", "X"])
        .output()
        .unwrap();
    let run_stdout = String::from_utf8_lossy(&run_out.stdout);
    let run_stderr = String::from_utf8_lossy(&run_out.stderr);
    assert_eq!(
        run_out.status.code(),
        Some(0),
        "TC5 x run 应成功:\nstdout={run_stdout}\nstderr={run_stderr}"
    );
    assert!(run_stdout.contains("你好,X"), "TC5 x run 输出不对: {run_stdout}");
    assert!(
        !run_stderr.contains("not from the same build") && !run_stderr.contains("has no digest"),
        "TC5 x run 不应报配对警告: stderr={run_stderr}"
    );

    let test_out = Command::new(&x)
        .args(["test", pkg.to_str().unwrap(), "--json"])
        .output()
        .unwrap();
    let test_stdout = String::from_utf8_lossy(&test_out.stdout);
    let test_stderr = String::from_utf8_lossy(&test_out.stderr);
    assert_eq!(
        test_out.status.code(),
        Some(0),
        "TC5 x test 应成功:\nstdout={test_stdout}\nstderr={test_stderr}"
    );
    assert!(
        !test_stderr.contains("not from the same build") && !test_stderr.contains("has no digest"),
        "TC5 x test 不应报配对警告: stderr={test_stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}
