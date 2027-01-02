//! I2 智能体运行库（x_code CD1–CD12、x_mcp MP1–MP2/MP14、x_pdf PF1–PF5/PF7、x_shell SH1–SH6/SH9–SH16）
//! 与 I3（x lsp / x_code 从接口找实现 IM1–IM7）测试。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_i2i3_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn x_bin() -> PathBuf {
    let file = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let p = root.join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 x: {:?}", p);
    p
}

#[test]
fn i2_code_and_i3_implementations() {
    let dir = temp_dir("code_i3");
    fs::write(dir.join("x.pack"), "pack cdi3 @1.0.0\n").unwrap();
    fs::write(
        dir.join("api.x"),
        r#"/// 计费接口。
pub interface Billing @1 {
    /// 查询余额。
    fn balance() -> I64
}

/// 无人实现的接口。
pub interface Unused @1 {
    /// 空方法。
    fn ping() -> I64
}
"#,
    )
    .unwrap();
    // 带 CRLF 与中文
    fs::write(
        dir.join("main.x"),
        "/// 账本实现。\r\nstrand Ledger @1 {\r\n    /// 提供计费。\r\n    give bill: Billing@1\r\n    weave {\r\n        provide bill = self\r\n    }\r\n    fn balance() -> I64 {\r\n        return 42\r\n    }\r\n}\r\n\r\n/// 消费者。\r\nstrand Shop @1 {\r\n    need bill: Billing@1\r\n    /// 读取余额。\r\n    tool check() -> I64 {\r\n        return bill.balance()\r\n    }\r\n}\r\n",
    )
    .unwrap();

    let code = x_code::Code::start(&x_bin(), &dir).expect("Code::start");

    // CD1: 跨文件定义
    let def = code.definition("main.x", 15, "Billing").expect("definition Billing");
    assert!(def.contains("api.x:2"), "CD1 Billing 定义应在 api.x:2:\n{def}");

    // CD2: 引用（含定义处）
    let refs = code.references("api.x", 2, "Billing").expect("references Billing");
    assert!(refs.contains("api.x:2") && refs.contains("main.x:4") && refs.contains("main.x:15"), "CD2 引用不全:\n{refs}");

    // CD3 & CD4: 说明与大纲
    let hov = code.about("api.x", 2, "Billing").expect("about Billing");
    assert!(hov.contains("Billing"), "CD3 about 应含 Billing:\n{hov}");
    let outl = code.outline("main.x").expect("outline main.x");
    assert!(outl.contains("Ledger") && outl.contains("Shop"), "CD4 大纲应含两根线:\n{outl}");

    // I3 IM1/IM2/IM4/IM7: implementations
    let impls = code
        .implementations("api.x", 2, "Billing")
        .expect("implementations Billing");
    assert!(impls.contains("main.x:2") && impls.contains("Ledger"), "IM1/IM7 应找到 Ledger:\n{impls}");

    let mem_impls = code
        .implementations("main.x", 18, "balance")
        .expect("implementations balance");
    assert!(mem_impls.contains("main.x:8"), "IM2 应找到 balance 实现:\n{mem_impls}");

    let unused_impls = code.implementations("api.x", 8, "Unused");
    assert!(
        unused_impls.as_ref().map(|s| s.contains("no strand provides") || s.is_empty()).unwrap_or(true),
        "IM4/IM7 无人实现的接口应清楚说明: {unused_impls:?}"
    );

    // CD11: 越界路径 / 非 .x 文件报错
    assert!(code.outline("../outside.x").is_err(), "CD11 越界路径应报错");
    assert!(code.outline("x.pack").is_err(), "CD11 非 .x 文件应报错");

    drop(code);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn i2_pdf_pf1_to_pf5_and_pf7() {
    let dir = temp_dir("pdf");
    let pdf_path = dir.join("sample.pdf");
    // 构造一个合法的最小 1 页 PDF（含 "Hello PDF"）
    let mut pdf = Vec::<u8>::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::new();
    let objs: [&[u8]; 5] = [
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>\nendobj\n",
        b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        b"5 0 obj\n<< /Length 44 >>\nstream\nBT /F1 18 Tf 20 100 Td (Hello PDF) Tj ET\nendstream\nendobj\n",
    ];
    for o in objs {
        offsets.push(pdf.len());
        pdf.extend_from_slice(o);
    }
    let xref_pos = pdf.len();
    pdf.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n").as_bytes(),
    );
    fs::write(&pdf_path, &pdf).unwrap();

    #[cfg(not(windows))]
    {
        for r in [
            x_pdf::pages(&pdf_path).map(|_| ()),
            x_pdf::text(&pdf_path).map(|_| ()),
            x_pdf::draw(&pdf_path, 1, 200).map(|_| ()),
        ] {
            let err = r.expect_err("PF7 Linux 应报错");
            assert!(
                err.contains("reading PDF files is not supported on this system yet"),
                "PF7 报错文字不符: {err}"
            );
        }
    }

    #[cfg(windows)]
    {
        // PF1: 页数
        assert_eq!(x_pdf::pages(&pdf_path).expect("PF1 pages"), 1);
        // PF2: 文字
        let texts = x_pdf::text(&pdf_path).expect("PF2 text");
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains("Hello PDF"), "PF2 应抽出 Hello PDF: {texts:?}");
        // PF3: 画图 PNG，宽 200；超大宽不超过 8000
        let png = x_pdf::draw(&pdf_path, 1, 200).expect("PF3 draw");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "PF3 应为合法 PNG");
        let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        assert_eq!(w, 200, "PF3 宽应为 200");
        assert!(h > 100 && h < 160, "PF3 高应按 300x200 比例: {h}");

        let big = x_pdf::draw(&pdf_path, 1, 20_000).expect("PF3 big width");
        let bw = u32::from_be_bytes([big[16], big[17], big[18], big[19]]);
        let bh = u32::from_be_bytes([big[20], big[21], big[22], big[23]]);
        assert!(bw <= 8000 && bh <= 8000, "PF3 超大宽高应限在 8000 内: {bw}x{bh}");

        // PF4: 出错情况
        assert!(x_pdf::draw(&pdf_path, 0, 100).is_err(), "PF4 页 0 应报错");
        assert!(x_pdf::draw(&pdf_path, 2, 100).is_err(), "PF4 超出页数应报错");
        assert!(x_pdf::pages(&dir.join("missing.pdf")).is_err(), "PF4 缺文件应报错");
        let bad = dir.join("not.pdf");
        fs::write(&bad, b"not a pdf").unwrap();
        assert!(x_pdf::pages(&bad).is_err(), "PF4 非 PDF 应报错");

        // PF5: 返回后文件不占着，马上能删
        fs::remove_file(&pdf_path).expect("PF5 返回后文件应可立即删除");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn i2_shell_sh1_to_sh6_sh9_sh10_sh12_to_sh16() {
    let dir = temp_dir("shell");

    // SH1/SH2/SH3: 退出码 0、exit 7、中文输出
    let cmd_ok = if cfg!(windows) {
        "Write-Output '你好Shell'"
    } else {
        "printf '你好Shell\\n'"
    };
    let job = x_shell::Job::start(cmd_ok, &dir).expect("SH1 start");
    let code = job.wait(Duration::from_secs(5));
    assert_eq!(code, Some(0), "SH1 成功应退出码 0");
    let out = job.read();
    assert!(out.contains("你好Shell"), "SH3 中文输出应完整: {out:?}");

    let job7 = x_shell::Job::start("exit 7", &dir).expect("SH1 exit 7");
    assert_eq!(job7.wait(Duration::from_secs(5)), Some(7), "SH1 exit 7 应返回 7");

    // SH9: 隐藏秘密环境变量，保留 PATH，看不到 X_COMMAND
    let cmd_env = if cfg!(windows) {
        "Write-Output \"P=$($env:PATH.Length -gt 0);XC=$($null -ne $env:X_COMMAND)\""
    } else {
        "printf 'P=%s;XC=%s\\n' \"$([ -n \"$PATH\" ] && echo True || echo False)\" \"$([ -n \"$X_COMMAND\" ] && echo True || echo False)\""
    };
    let jenv = x_shell::Job::start(cmd_env, &dir).expect("SH9 env");
    assert_eq!(jenv.wait(Duration::from_secs(5)), Some(0));
    let eout = jenv.read();
    assert!(eout.contains("P=True") && eout.contains("XC=False"), "SH9 环境不符: {eout:?}");

    // SH6: stop 结束长命令
    let long_cmd = if cfg!(windows) {
        "ping -n 37 127.0.0.1"
    } else {
        "sleep 37"
    };
    let jlong = x_shell::Job::start(long_cmd, &dir).expect("SH6 long");
    jlong.stop();
    assert!(jlong.wait(Duration::from_secs(3)).is_some(), "SH6 stop 后 wait 应为 Some");

    // SH10: 不存在目录与含 \0 命令报错
    assert!(x_shell::Job::start("echo hi", &dir.join("no_such_dir")).is_err());
    assert!(x_shell::Job::start("echo \0 bad", &dir).is_err());

    // SH12/SH13/SH15/SH16: refuse & warns 只看不运行
    assert!(x_shell::refuse("python -c 'print(1)'").is_some(), "SH12 python 应拒绝");
    assert!(x_shell::refuse("git status").is_none(), "SH13 git status 不应误伤");
    assert!(x_shell::warns("git status").is_none(), "SH15 git status 不应警告");
    assert!(x_shell::warns("echo \"rm -rf /\"").is_none(), "SH15 echo 字符串不应警告");
    let marker = dir.join("should_not_exist.txt");
    let _ = x_shell::refuse(&format!("echo hi > \"{}\"", marker.display()));
    let _ = x_shell::warns(&format!("echo hi > \"{}\"", marker.display()));
    assert!(!marker.exists(), "SH16 refuse/warns 不得运行命令");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn i2_mcp_mp1_mp2_mp14_config_and_redaction() {
    let cfg_json = r#"{
  "mcpServers": {
    "local_stdio": {
      "command": "echo",
      "args": ["hi"],
      "env": { "SECRET_API_KEY": "${X_TEST_UNSET_VAR:-fallback_secret}" }
    },
    "local_http": {
      "url": "http://127.0.0.1:9999/mcp",
      "headers": { "Authorization": "Bearer super_secret_token" }
    }
  }
}"#;

    let cfgs = x_mcp::read(cfg_json).expect("MP1 读取合法 .mcp.json");
    assert_eq!(cfgs.len(), 2);

    // MP14: Debug 不得泄露请求头和环境变量里的密钥
    let dbg = format!("{cfgs:?}");
    assert!(
        !dbg.contains("super_secret_token") && !dbg.contains("fallback_secret"),
        "MP14 Debug 泄露了敏感值:\n{dbg}"
    );

    // MP2: 拒绝非本机 http://、带用户名密码的 URL、含换行的请求头
    for bad_json in [
        r#"{"mcpServers":{"bad":{"url":"http://localhost.example.com/mcp"}}}"#,
        r#"{"mcpServers":{"bad":{"url":"https://user:pass@example.com/mcp"}}}"#,
        r#"{"mcpServers":{"bad":{"url":"https://example.com/mcp","headers":{"X-A":"a\nb"}}}}"#,
    ] {
        assert!(x_mcp::read(bad_json).is_err(), "MP2 应拒绝非法配置: {bad_json}");
    }
}
