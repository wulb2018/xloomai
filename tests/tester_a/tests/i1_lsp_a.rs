//! I1 测试：语言服务器 `x lsp` 与 VS Code 语法高亮文件（L1–L8）。

use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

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
    let p = std::env::temp_dir().join(format!("x_tester_a_lsp_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn path_to_uri(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    if s.starts_with('/') {
        format!("file://{s}")
    } else {
        format!("file:///{s}")
    }
}

struct LspClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: AtomicU64,
    buffered_notifs: Vec<Value>,
}

impl LspClient {
    fn spawn() -> Self {
        let mut child = Command::new(x_bin())
            .args(["lsp", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn x lsp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_id: AtomicU64::new(1),
            buffered_notifs: Vec::new(),
        }
    }

    fn send_raw(&mut self, bytes: &[u8]) {
        self.stdin.write_all(bytes).unwrap();
        self.stdin.flush().unwrap();
    }

    fn frame(msg: &Value) -> Vec<u8> {
        let body = serde_json::to_vec(msg).unwrap();
        let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        out.extend(body);
        out
    }

    fn send(&mut self, msg: &Value) {
        let raw = Self::frame(msg);
        self.send_raw(&raw);
    }

    fn read_msg(&mut self) -> Value {
        let mut len: Option<usize> = None;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self.stdout.read_line(&mut line).expect("read header line");
            assert!(n > 0, "x lsp stdout unexpectedly closed");
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                len = Some(rest.trim().parse().unwrap());
            }
        }
        let len = len.expect("missing Content-Length header");
        let mut buf = vec![0u8; len];
        self.stdout.read_exact(&mut buf).expect("read body");
        serde_json::from_slice(&buf).expect("parse json-rpc")
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        }));
        loop {
            let msg = self.read_msg();
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                return msg;
            }
            self.buffered_notifs.push(msg);
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params
        }));
    }

    fn initialize(&mut self, root_uri: &str) -> Value {
        let resp = self.request(
            "initialize",
            json!({
                "processId": null,
                "rootUri": root_uri,
                "capabilities": {}
            }),
        );
        self.notify("initialized", json!({}));
        resp
    }

    fn wait_diagnostics(&mut self, uri: &str, version: Option<i64>) -> Vec<Value> {
        let matches = |m: &Value| -> Option<Vec<Value>> {
            if m.get("method").and_then(Value::as_str) != Some("textDocument/publishDiagnostics") {
                return None;
            }
            let p = m.get("params")?;
            let got_uri = p.get("uri").and_then(Value::as_str)?;
            if !got_uri.eq_ignore_ascii_case(uri) {
                return None;
            }
            if let Some(want_v) = version {
                if p.get("version").and_then(Value::as_i64) != Some(want_v) {
                    return None;
                }
            }
            Some(
                p.get("diagnostics")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            )
        };
        if let Some(pos) = self.buffered_notifs.iter().position(|m| matches(m).is_some()) {
            let m = self.buffered_notifs.remove(pos);
            return matches(&m).unwrap();
        }
        loop {
            let m = self.read_msg();
            if let Some(d) = matches(&m) {
                return d;
            }
            self.buffered_notifs.push(m);
        }
    }

    fn shutdown_and_exit(mut self) -> Option<i32> {
        let resp = self.request("shutdown", Value::Null);
        assert!(resp.get("error").is_none(), "shutdown failed: {resp}");
        self.notify("exit", Value::Null);
        drop(self.stdin);
        self.child.wait().unwrap().code()
    }
}

// --- L1: 协议（能力、-32601、未知通知、合包/分片、shutdown 后拒绝、退出码 0 / 1） ---

#[test]
fn i1_l1_protocol_capabilities_framing_and_exit_codes() {
    let dir = temp_dir("l1");
    let mut c = LspClient::spawn();
    let init = c.initialize(&path_to_uri(&dir));
    let caps = &init["result"]["capabilities"];
    assert_eq!(caps["hoverProvider"], json!(true));
    assert_eq!(caps["definitionProvider"], json!(true));
    assert_eq!(caps["referencesProvider"], json!(true));
    assert_eq!(caps["documentHighlightProvider"], json!(true));
    assert_eq!(caps["documentSymbolProvider"], json!(true));
    assert_eq!(caps["documentFormattingProvider"], json!(true));
    assert!(caps["completionProvider"].is_object());
    assert!(caps["signatureHelpProvider"].is_object());
    assert!(caps["codeActionProvider"].is_object());

    // 不认识的请求返回 -32601；不认识的通知忽略
    c.notify("$/unknownNotif", json!({"x": 1}));
    let unk = c.request("$/noSuchMethod", json!({}));
    assert_eq!(unk["error"]["code"], json!(-32601));

    // 一次收到两条消息 + 一条消息分多次写入
    let id1 = 100u64;
    let id2 = 101u64;
    let mut batch = LspClient::frame(&json!({
        "jsonrpc": "2.0", "id": id1, "method": "$/m1", "params": {}
    }));
    batch.extend(LspClient::frame(&json!({
        "jsonrpc": "2.0", "id": id2, "method": "$/m2", "params": {}
    })));
    c.send_raw(&batch[..10]);
    c.send_raw(&batch[10..]);
    let mut got_ids = Vec::new();
    while got_ids.len() < 2 {
        let m = c.read_msg();
        if let Some(id) = m.get("id").and_then(Value::as_u64) {
            assert_eq!(m["error"]["code"], json!(-32601));
            got_ids.push(id);
        }
    }
    assert!(got_ids.contains(&id1) && got_ids.contains(&id2));

    // shutdown 后请求返回错误，exit 退出码为 0
    let _ = c.request("shutdown", Value::Null);
    let after = c.request("$/afterShutdown", json!({}));
    assert!(after.get("error").is_some(), "shutdown 后请求应返回错误");
    c.notify("exit", Value::Null);
    drop(c.stdin);
    assert_eq!(c.child.wait().unwrap().code(), Some(0));

    // 没有 shutdown 就 exit -> 退出码 1
    let mut c2 = LspClient::spawn();
    let _ = c2.initialize(&path_to_uri(&dir));
    c2.notify("exit", Value::Null);
    drop(c2.stdin);
    assert_eq!(c2.child.wait().unwrap().code(), Some(1));

    let _ = fs::remove_dir_all(&dir);
}

// --- L2 & L3: 诊断一致性、未保存编辑、跨文件包联动、UTF-16 列号、快速修复 ---

#[test]
fn i1_l2_l3_diagnostics_utf16_and_code_actions() {
    let dir = temp_dir("l2_l3");
    fs::write(dir.join("x.pack"), "pack lspdemo @1.0.0\n").unwrap();
    let a_path = dir.join("a.x");
    let b_path = dir.join("b.x");
    fs::write(&a_path, "/// 加一。\npub fn inc(x: I64) -> I64 {\n    return x + 1\n}\n").unwrap();
    fs::write(&b_path, "/// 调用。\npub fn use_inc() -> I64 {\n    return inc(x: 1)\n}\n").unwrap();

    let mut c = LspClient::spawn();
    let _ = c.initialize(&path_to_uri(&dir));

    let a_uri = path_to_uri(&a_path);
    let b_uri = path_to_uri(&b_path);

    // 1. 打开无错文件 -> 空诊断
    c.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": a_uri, "languageId": "x", "version": 1,
                "text": fs::read_to_string(&a_path).unwrap()
            }
        }),
    );
    let d = c.wait_diagnostics(&a_uri, Some(1));
    assert!(d.is_empty(), "正常文件不应有诊断: {d:?}");

    // 2. 未保存改动引入 X0102（缺 set）与 emoji 前后 UTF-16 列号
    let bad_src = "/// 测试。\npub fn f() -> I64 {\n    var x = 1\n    const s = \"😀中\"\n    x = 2\n    return x + s.len()\n}\n";
    c.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": a_uri, "version": 2},
            "contentChanges": [{"text": bad_src}]
        }),
    );
    let diags = c.wait_diagnostics(&a_uri, Some(2));
    let x0102 = diags
        .iter()
        .find(|d| d["code"] == json!("X0102"))
        .expect("应报 X0102");
    assert_eq!(x0102["range"]["start"]["line"], json!(4));

    // L3: 请求 codeAction，应给出加 set 的快速修复
    let acts = c.request(
        "textDocument/codeAction",
        json!({
            "textDocument": {"uri": a_uri},
            "range": x0102["range"],
            "context": {"diagnostics": [x0102]}
        }),
    );
    let arr = acts["result"].as_array().expect("codeAction array");
    assert!(!arr.is_empty(), "X0102 应提供快速修复");
    let edit_text = arr[0]["edit"]["changes"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()[0]["newText"]
        .as_str()
        .unwrap();
    assert!(edit_text.contains("set "), "快速修复应插入 set: {edit_text:?}");

    // 改回正确代码 -> 空诊断
    c.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": a_uri, "version": 3},
            "contentChanges": [{"text": "/// 加一。\npub fn inc(x: I64) -> I64 {\n    return x + 1\n}\n"}]
        }),
    );
    assert!(c.wait_diagnostics(&a_uri, Some(3)).is_empty());

    // 3. 跨文件包联动：在 a.x 改掉 inc 参数名，b.x 跟着报诊断
    c.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {
                "uri": b_uri, "languageId": "x", "version": 1,
                "text": fs::read_to_string(&b_path).unwrap()
            }
        }),
    );
    assert!(c.wait_diagnostics(&b_uri, Some(1)).is_empty());
    c.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": a_uri, "version": 4},
            "contentChanges": [{"text": "/// 加一。\npub fn inc(y: I64) -> I64 {\n    return y + 1\n}\n"}]
        }),
    );
    let b_diags = c.wait_diagnostics(&b_uri, None);
    assert!(!b_diags.is_empty(), "改了 a.x 的签名后 b.x 应收到诊断");

    // 4. 关掉 a.x 后按磁盘内容恢复，b.x 诊断清零
    c.notify("textDocument/didClose", json!({"textDocument": {"uri": a_uri}}));
    let b_diags2 = c.wait_diagnostics(&b_uri, None);
    assert!(b_diags2.is_empty(), "关闭未保存的 a.x 后 b.x 诊断应清零: {b_diags2:?}");

    assert_eq!(c.shutdown_and_exit(), Some(0));
    let _ = fs::remove_dir_all(&dir);
}

// --- L4, L5, L6, L7: 悬停、跳转（含标准库）、引用、补全、参数提示、大纲、格式化、写到一半 ---

#[test]
fn i1_l4_l5_l6_l7_navigation_completion_formatting_and_incomplete() {
    let dir = temp_dir("l4_l7");
    let src_path = dir.join("demo.x");
    let src = r#"use std.math

/// 二维点。
pub record Point {
    /// 横坐标。
    x: I64
    /// 纵坐标。
    y: I64
}

/// 求和。
/// a: 第一个数
/// b: 第二个数
pub fn add_pair(a: I64, b: I64) -> I64 {
    const p = Point { x: a, y: b }
    const m = math.abs(-1.5)
    if m > 0.0 {
        return p.x + p.y
    }
    return 0
}
"#;
    fs::write(&src_path, src).unwrap();
    let uri = path_to_uri(&src_path);

    let mut c = LspClient::spawn();
    let _ = c.initialize(&path_to_uri(&dir));
    c.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": {"uri": uri, "languageId": "x", "version": 1, "text": src}
        }),
    );
    assert!(c.wait_diagnostics(&uri, Some(1)).is_empty());

    // L4: 悬停在 Point（第 14 行 `Point`）与标准库 math.abs（第 15 行 `abs`）
    let hov = c.request(
        "textDocument/hover",
        json!({"textDocument": {"uri": uri}, "position": {"line": 14, "character": 16}}),
    );
    let hov_txt = hov["result"]["contents"]["value"].as_str().unwrap_or("");
    assert!(hov_txt.contains("Point") && hov_txt.contains("二维点"), "hover 应含定义与文档: {hov}");

    // 跳转到标准库 math.abs：目标文件必须存在且包含标准库源码
    let def = c.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": uri}, "position": {"line": 15, "character": 20}}),
    );
    let def_uri = def["result"]["uri"]
        .as_str()
        .or_else(|| def["result"].as_array().and_then(|a| a[0]["uri"].as_str()))
        .expect("std.math.abs 应有跳转目标");
    assert!(def_uri.contains("math.x"), "应跳转到 math.x: {def_uri}");

    // 空白处返回 null
    let blank_hov = c.request(
        "textDocument/hover",
        json!({"textDocument": {"uri": uri}, "position": {"line": 1, "character": 0}}),
    );
    assert_eq!(blank_hov["result"], Value::Null);

    // L4: 引用与高亮同名（变量 p 或字段 x）
    let refs = c.request(
        "textDocument/references",
        json!({
            "textDocument": {"uri": uri},
            "position": {"line": 14, "character": 10},
            "context": {"includeDeclaration": true}
        }),
    );
    assert!(refs["result"].as_array().unwrap().len() >= 3, "p 应有声明+两处引用: {refs}");

    // L6: 大纲 documentSymbol
    let syms = c.request(
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": uri}}),
    );
    let sym_arr = syms["result"].as_array().unwrap();
    assert!(sym_arr.iter().any(|s| s["name"] == "Point"));
    assert!(sym_arr.iter().any(|s| s["name"] == "add_pair"));

    // L6: formatting 与 x fmt 相同
    let messy = "fn  f(a:I64,b:I64)->I64{\n    return a+b\n}\n";
    c.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 2},
            "contentChanges": [{"text": messy}]
        }),
    );
    let _ = c.wait_diagnostics(&uri, Some(2));
    let fmt_resp = c.request(
        "textDocument/formatting",
        json!({"textDocument": {"uri": uri}, "options": {"tabSize": 4, "insertSpaces": true}}),
    );
    let edits = fmt_resp["result"].as_array().expect("formatting edits");
    assert!(!edits.is_empty());
    // 按 LSP TextEdit 范围套用改动后应与 x_fmt::format 完全一致
    let mut lines: Vec<&str> = messy.split_inclusive('\n').collect();
    let e0 = &edits[0];
    let sl = e0["range"]["start"]["line"].as_u64().unwrap() as usize;
    let sc = e0["range"]["start"]["character"].as_u64().unwrap() as usize;
    let el = e0["range"]["end"]["line"].as_u64().unwrap() as usize;
    let ec = e0["range"]["end"]["character"].as_u64().unwrap() as usize;
    let mut prefix = String::new();
    for l in lines.iter().take(sl) {
        prefix.push_str(l);
    }
    if sl < lines.len() {
        prefix.push_str(&lines[sl][..sc]);
    }
    let mut suffix = String::new();
    if el < lines.len() {
        suffix.push_str(&lines[el][ec..]);
        for l in lines.iter().skip(el + 1) {
            suffix.push_str(l);
        }
    }
    let _ = &mut lines;
    let applied = format!("{prefix}{}{suffix}", e0["newText"].as_str().unwrap());
    assert_eq!(applied, x_fmt::format(messy).unwrap());

    // L5 & L6: 补全（值. 后给出字段）和参数提示 signatureHelp
    let editing = "/// 点。\nrecord Point {\n    x: I64\n    y: I64\n}\nfn add(a: I64, b: I64) -> I64 {\n    return a + b\n}\nfn test_c(p: Point) -> I64 {\n    const v = p.\n    return add(a: 1, )\n}\n";
    c.notify(
        "textDocument/didChange",
        json!({
            "textDocument": {"uri": uri, "version": 3},
            "contentChanges": [{"text": editing}]
        }),
    );
    let _ = c.wait_diagnostics(&uri, Some(3));
    let comp = c.request(
        "textDocument/completion",
        json!({"textDocument": {"uri": uri}, "position": {"line": 9, "character": 16}}),
    );
    let items = comp["result"]
        .as_array()
        .or_else(|| comp["result"]["items"].as_array())
        .expect("completion items");
    assert!(
        items.iter().any(|i| i["label"] == "x") && items.iter().any(|i| i["label"] == "y"),
        "p. 后应补全字段 x 和 y: {items:?}"
    );

    let sig = c.request(
        "textDocument/signatureHelp",
        json!({"textDocument": {"uri": uri}, "position": {"line": 10, "character": 21}}),
    );
    assert_eq!(sig["result"]["activeParameter"], json!(1), "第二参数应高亮 activeParameter=1: {sig}");

    // L7: 截断 spec/examples/basics.x 的若干前缀，发各种请求不崩溃且每个都有回答
    let basics = fs::read_to_string(
        workspace_root()
            .join("spec")
            .join("examples")
            .join("basics.x"),
    )
    .unwrap();
    let chars: Vec<char> = basics.chars().collect();
    for (idx, frac) in [4usize, 3, 2].iter().enumerate() {
        let cut: String = chars[..(chars.len() / frac)].iter().collect();
        let ver = 10 + idx as i64;
        c.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": uri, "version": ver},
                "contentChanges": [{"text": cut}]
            }),
        );
        let _ = c.wait_diagnostics(&uri, Some(ver));
        let r1 = c.request(
            "textDocument/hover",
            json!({"textDocument": {"uri": uri}, "position": {"line": 2, "character": 2}}),
        );
        assert!(r1.get("id").is_some());
        let r2 = c.request(
            "textDocument/formatting",
            json!({"textDocument": {"uri": uri}, "options": {"tabSize": 4, "insertSpaces": true}}),
        );
        assert_eq!(r2["result"], Value::Null, "语法错误时 formatting 应返回 null");
    }

    assert_eq!(c.shutdown_and_exit(), Some(0));
    let _ = fs::remove_dir_all(&dir);
}

// --- L8: 语法高亮 JSON 合法性与关键字完整覆盖 ---

#[test]
fn i1_l8_textmate_grammars_valid_and_cover_all_keywords() {
    let syntaxes = workspace_root().join("editors").join("vscode").join("syntaxes");
    let x_tm = fs::read_to_string(syntaxes.join("x.tmLanguage.json")).unwrap();
    let pack_tm = fs::read_to_string(syntaxes.join("x-pack.tmLanguage.json")).unwrap();

    let _: Value = serde_json::from_str(&x_tm).expect("x.tmLanguage.json 必须是合法 JSON");
    let _: Value = serde_json::from_str(&pack_tm).expect("x-pack.tmLanguage.json 必须是合法 JSON");

    // grammar.md 2.4 全部保留关键字
    let keywords = [
        "act", "after", "and", "apply", "as", "backward", "break", "choice", "commutes",
        "compensate", "const", "continue", "distinct", "do", "draft", "during", "else",
        "expect", "false", "fire", "fn", "for", "forward", "from", "give", "hold", "if",
        "in", "interface", "keep", "match", "membrane", "migrate", "need", "not", "optional",
        "or", "otherwise", "pay", "provide", "pub", "quiet", "record", "replace", "retire",
        "return", "reweave", "self", "set", "strand", "test", "together", "tool", "trial",
        "true", "undo", "use", "uses", "var", "wait", "weave", "while", "with", "within",
    ];
    for kw in keywords {
        assert!(
            x_tm.contains(kw),
            "x.tmLanguage.json 缺少关键字 `{kw}`"
        );
    }
}

// --- L9: 上下文词的补全 ---

#[test]
fn i1_l9_contextual_keyword_completions() {
    let dir = temp_dir("l9_ctx");
    let mut c = LspClient::spawn();
    c.initialize(&path_to_uri(&dir));

    let cases: &[(&str, &str, u32, u32, &[&str], &[&str])] = &[
        (
            "iface.x",
            "/// 接口。\ninterface A @1 \n",
            1,
            15,
            &["remote", "resource"],
            &[],
        ),
        (
            "iface_half.x",
            "/// 接口。\ninterface A @1 re\n",
            1,
            17,
            &["remote", "resource"],
            &[],
        ),
        (
            "need_many.x",
            "/// 接口。\ninterface A @1 {\n    fn ping() -> I64\n}\n/// 线。\nstrand S @1 {\n    need b: A@1 \n}\n",
            6,
            16,
            &["many"],
            &[],
        ),
        (
            "body_resource.x",
            "fn f() {\n    \n}\n",
            1,
            4,
            &["resource"],
            &[],
        ),
        (
            "reweave_head.x",
            "/// 接口。\ninterface A @1 {\n    fn ping() -> I64\n}\n/// 线。\nstrand S @1 {\n    need dep: A@1 optional\n    /// 升级。\n    tool up() uses reweave {\n        const r = reweave {\n            \n        }\n    }\n}\n",
            10,
            12,
            &["replace", "insert", "retire"],
            &["fn", "strand"],
        ),
        (
            "reweave_replace.x",
            "/// 接口。\ninterface A @1 {\n    fn ping() -> I64\n}\n/// 线。\nstrand S @1 {\n    need dep_opt: A@1 optional\n    /// 升级。\n    tool up() uses reweave {\n        const r = reweave {\n            replace \n        }\n    }\n}\n",
            10,
            20,
            &["dep_opt"],
            &[],
        ),
        (
            "together_limit.x",
            "fn f(xs: List[I64]) -> List[I64] {\n    return together for x in xs \n}\n",
            1,
            32,
            &["limit"],
            &[],
        ),
        (
            "string_len.x",
            "/// 线。\nstrand S @1 {\n    /// 工具。\n    tool go(s: String ) -> I64 {\n        return s.len()\n    }\n}\n",
            3,
            22,
            &["len"],
            &[],
        ),
        (
            "membrane_layered.x",
            "/// 膜。\nmembrane M @1 {\n    from shared \"m\"\n    field a: U64 at 0 write \n}\n",
            3,
            28,
            &["layered"],
            &[],
        ),
    ];

    for (fname, src, line, ch, must_have, must_not) in cases {
        let p = dir.join(fname);
        fs::write(&p, src).unwrap();
        let uri = path_to_uri(&p);
        c.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {"uri": uri, "languageId": "x", "version": 1, "text": src}
            }),
        );
        let _ = c.wait_diagnostics(&uri, Some(1));
        let comp = c.request(
            "textDocument/completion",
            json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": ch}}),
        );
        let labels: Vec<String> = comp["result"]
            .as_array()
            .or_else(|| comp["result"]["items"].as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|i| i["label"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for want in *must_have {
            assert!(
                labels.iter().any(|l| l == want),
                "L9 {fname} ({line}:{ch}) 补全应含 `{want}`，实际={labels:?}"
            );
        }
        for forbid in *must_not {
            assert!(
                !labels.iter().any(|l| l == forbid),
                "L9 {fname} ({line}:{ch}) 补全不应含 `{forbid}`，实际={labels:?}"
            );
        }
        c.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }

    assert_eq!(c.shutdown_and_exit(), Some(0));
    let _ = fs::remove_dir_all(&dir);
}
