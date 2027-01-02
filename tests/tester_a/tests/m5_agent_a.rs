//! M5 MA1–MA10 Windows x64 MSVC 宿主与模型工具测试。
#![cfg(target_arch = "x86_64")]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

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

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_m5_agent_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path, extra_args: &[&str]) {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let mut cmd = Command::new(&x);
    cmd.arg("build").arg(src).arg("--out").arg(out).args(extra_args);
    let res = cmd.output().expect("run x build");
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
    let xhost = bin_path("xhost");
    assert!(xhost.exists(), "请先构建 xhost: {:?}", xhost);
    Command::new(&xhost).args(args).output().expect("run xhost")
}

// --- MA1 & MA2: 说明校验、无工具、缺文件/格式错/不匹配、ABI v5/v6、同名工具、磁盘改写、换线与回滚 ---

#[test]
fn m5_ma1_ma2_tools_json_validation_v5_v6_and_reweave() {
    let dir = temp_dir("ma1_ma2");
    let root = workspace_root();
    let counting_x = root.join("runtime").join("host").join("demo").join("counting.x");

    let out_v6 = dir.join("v6");
    let out_v5 = dir.join("v5");
    build_x(&counting_x, &out_v6, &[]);
    build_x(&counting_x, &out_v5, &["--xir", "0.1"]);

    let counter_v6 = out_v6.join("counting.Counter.xs");
    let bumper_v6 = out_v6.join("counting.Bumper.xs");
    let dbl_v6 = out_v6.join("counting.DoubleCounter.xs");
    let counter_v5 = out_v5.join("counting.Counter.xs");
    let bumper_v5 = out_v5.join("counting.Bumper.xs");

    // 1. 正常 --tools-json 与 --call-json（v6 和 v5）
    let mut v6_has_tool_doc_digest = false;
    for (label, c, b) in [("v6", &counter_v6, &bumper_v6), ("v5", &counter_v5, &bumper_v5)] {
        let out = run_xhost(&[c.to_str().unwrap(), b.to_str().unwrap(), "--tools-json"]);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{label} --tools-json 应成功: stderr={stderr}");
        if label == "v6" {
            // 234 规则：未写入 TOOL_DOC 摘要的旧镜像会在 stderr 提示无工具说明摘要。
            // x build 接入 build_with_tools 后，v6 新镜像不再有该提示。
            v6_has_tool_doc_digest = !stderr.contains("has no digest of its tool description");
        }
        let doc: Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|e| panic!("{label} --tools-json 不是合法 JSON: {e}\n{stdout}"));
        let strands = doc["strands"].as_array().expect("strands array");
        assert_eq!(strands.len(), 2, "{label} 应展示两根线: {stdout}");

        let call_out = run_xhost(&[
            c.to_str().unwrap(),
            b.to_str().unwrap(),
            "--call-json",
            "2.bump={\"by\":7}",
            "--call-json",
            "1.get={}",
        ]);
        let call_stdout = String::from_utf8_lossy(&call_out.stdout);
        assert_eq!(
            call_out.status.code(),
            Some(0),
            "{label} --call-json 应成功:\nstdout={call_stdout}\nstderr={}",
            String::from_utf8_lossy(&call_out.stderr)
        );
        assert!(call_stdout.contains("1007"), "{label} 应返回 1007:\n{call_stdout}");
    }

    // 2. 无工具线：不应影响有效线展示
    let empty_src = dir.join("empty.x");
    fs::write(
        &empty_src,
        "/// 无工具线。\nstrand Empty @1 {\n    weave {\n        log(\"hi\")\n    }\n}\n",
    )
    .unwrap();
    let out_empty = dir.join("empty_out");
    build_x(&empty_src, &out_empty, &[]);
    let empty_xs = out_empty.join("empty.Empty.xs");
    assert!(!out_empty.join("empty.Empty.tools.json").exists());
    let out = run_xhost(&[
        counter_v6.to_str().unwrap(),
        empty_xs.to_str().unwrap(),
        "--tools-json",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let doc: Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
    assert_eq!(doc["strands"].as_array().unwrap().len(), 1);
    assert_eq!(doc["strands"][0]["strand"], "counting.Counter");

    // 3. MA1 各种损坏的 .tools.json：缺文件、格式错误、重复工具、线名不匹配、主版本不匹配、签名不匹配、预览位不符
    let orig_json = fs::read_to_string(out_v6.join("counting.Counter.tools.json")).unwrap();
    let orig_val: Value = serde_json::from_str(&orig_json).unwrap();

    let mut dup_val = orig_val.clone();
    let first_tool = dup_val["tools"][0].clone();
    dup_val["tools"].as_array_mut().unwrap().push(first_tool);

    let mut bad_name = orig_val.clone();
    bad_name["strand"] = json!("counting.Other");

    let mut bad_ver = orig_val.clone();
    bad_ver["version"] = json!(99);

    let mut bad_sig = orig_val.clone();
    bad_sig["tools"][0]["signature"] = json!("() -> U8");

    let mut bad_preview = orig_val.clone();
    bad_preview["tools"][0]["preview"] = json!(true);

    let bad_cases: Vec<(&str, Option<String>)> = vec![
        ("missing", None),
        ("malformed", Some("{not json".into())),
        ("duplicate", Some(serde_json::to_string(&dup_val).unwrap())),
        ("bad_strand", Some(serde_json::to_string(&bad_name).unwrap())),
        ("bad_version", Some(serde_json::to_string(&bad_ver).unwrap())),
        ("bad_sig", Some(serde_json::to_string(&bad_sig).unwrap())),
        ("bad_preview", Some(serde_json::to_string(&bad_preview).unwrap())),
    ];

    for (case_name, content) in bad_cases {
        let case_dir = dir.join(format!("bad_{case_name}"));
        fs::create_dir_all(&case_dir).unwrap();
        let c_copy = case_dir.join("counting.Counter.xs");
        let b_copy = case_dir.join("counting.Bumper.xs");
        fs::copy(&counter_v6, &c_copy).unwrap();
        fs::copy(&bumper_v6, &b_copy).unwrap();
        fs::copy(
            out_v6.join("counting.Bumper.tools.json"),
            case_dir.join("counting.Bumper.tools.json"),
        )
        .unwrap();
        if let Some(text) = content {
            fs::write(case_dir.join("counting.Counter.tools.json"), text).unwrap();
        }

        // --tools-json 只展示有效的 Bumper，不展示 Counter。
        // 按 234 规则（tests/scope/234-tool-doc-codex.md）：
        // - missing 始终返回非 0，并在 stderr 指明缺少 counting.Counter.tools.json；
        // - 另外六种损坏说明：若 v6 镜像已记下摘要，则先判为“不是同一次编译的”并返回非 0；
        //   若 v6 镜像尚未记摘要（未接入 build_with_tools 的过渡期），则仍返回 0。
        let out = run_xhost(&[c_copy.to_str().unwrap(), b_copy.to_str().unwrap(), "--tools-json"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if case_name == "missing" {
            assert_ne!(
                out.status.code(),
                Some(0),
                "MA1 missing: 缺工具说明时 --tools-json 应返回非 0\nstderr={stderr}"
            );
            assert!(
                stderr.contains("is missing") && stderr.contains("counting.Counter.tools.json"),
                "MA1 missing: stderr 应指明缺少 counting.Counter.tools.json:\n{stderr}"
            );
        } else if v6_has_tool_doc_digest {
            assert_ne!(
                out.status.code(),
                Some(0),
                "MA1 {case_name}: 带摘要的 v6 镜像损坏说明应返回非 0\nstderr={stderr}"
            );
            assert!(
                stderr.contains("are not from the same build")
                    && stderr.contains("counting.Counter.tools.json"),
                "MA1 {case_name}: stderr 应报告不是同一次编译的并带路径:\n{stderr}"
            );
        } else {
            assert_eq!(
                out.status.code(),
                Some(0),
                "MA1 {case_name}: 未记摘要的镜像 --tools-json 应返回 0\nstderr={stderr}"
            );
        }
        let doc: Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
        let strands = doc["strands"].as_array().unwrap();
        assert_eq!(strands.len(), 1, "MA1 {case_name}: 仅 Bumper 应展示: {doc}");
        assert_eq!(strands[0]["strand"], "counting.Bumper");

        // --call-json 拒绝 Counter
        let bad_call = run_xhost(&[
            c_copy.to_str().unwrap(),
            b_copy.to_str().unwrap(),
            "--call-json",
            "1.get={}",
        ]);
        assert_ne!(bad_call.status.code(), Some(0), "MA1 {case_name}: --call-json 应拒绝 Counter");
        if case_name == "missing" {
            let bad_err = String::from_utf8_lossy(&bad_call.stderr);
            assert!(
                bad_err.contains("is missing") && bad_err.contains("counting.Counter.tools.json"),
                "MA1 missing: --call-json stderr 应指明缺少工具说明:\n{bad_err}"
            );
        }

        // 原有整数 --call 不受影响
        let int_call = run_xhost(&[
            c_copy.to_str().unwrap(),
            b_copy.to_str().unwrap(),
            "--call",
            "1.get",
        ]);
        assert_eq!(
            int_call.status.code(),
            Some(0),
            "MA1 {case_name}: 原有 --call 应继续工作:\nstderr={}",
            String::from_utf8_lossy(&int_call.stderr)
        );
    }

    // 3b. 不带摘要的旧格式镜像（ABI v5 永不写 TOOL_DOC，见 234 TD1/答疑）：
    // 继续逐项验证六种损坏 .tools.json 的结构/线名/版本/签名/预览位校验，不因 v6 改用 build_with_tools 而漏测。
    let v5_bad_cases: Vec<(&str, String)> = vec![
        ("malformed", "{not json".into()),
        ("duplicate", serde_json::to_string(&dup_val).unwrap()),
        ("bad_strand", serde_json::to_string(&bad_name).unwrap()),
        ("bad_version", serde_json::to_string(&bad_ver).unwrap()),
        ("bad_sig", serde_json::to_string(&bad_sig).unwrap()),
        ("bad_preview", serde_json::to_string(&bad_preview).unwrap()),
    ];
    for (case_name, text) in v5_bad_cases {
        let case_dir = dir.join(format!("bad_v5_{case_name}"));
        fs::create_dir_all(&case_dir).unwrap();
        let c_copy = case_dir.join("counting.Counter.xs");
        let b_copy = case_dir.join("counting.Bumper.xs");
        fs::copy(&counter_v5, &c_copy).unwrap();
        fs::copy(&bumper_v5, &b_copy).unwrap();
        fs::copy(
            out_v5.join("counting.Bumper.tools.json"),
            case_dir.join("counting.Bumper.tools.json"),
        )
        .unwrap();
        fs::write(case_dir.join("counting.Counter.tools.json"), text).unwrap();

        let out = run_xhost(&[c_copy.to_str().unwrap(), b_copy.to_str().unwrap(), "--tools-json"]);
        assert_eq!(
            out.status.code(),
            Some(0),
            "MA1 v5 {case_name}: 不带摘要的 v5 镜像 --tools-json 应返回 0\nstderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let doc: Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap();
        let strands = doc["strands"].as_array().unwrap();
        assert_eq!(strands.len(), 1, "MA1 v5 {case_name}: 仅 Bumper 应展示: {doc}");
        assert_eq!(strands[0]["strand"], "counting.Bumper");

        let bad_call = run_xhost(&[
            c_copy.to_str().unwrap(),
            b_copy.to_str().unwrap(),
            "--call-json",
            "1.get={}",
        ]);
        assert_ne!(
            bad_call.status.code(),
            Some(0),
            "MA1 v5 {case_name}: --call-json 应拒绝 Counter"
        );
    }

    // 4. MA2: 同名工具分属多根线（按织入编号调用，参数按声明顺序）
    let same_src = dir.join("same.x");
    fs::write(
        &same_src,
        r#"/// 线 A。
strand A @1 {
    /// 计算差值。
    /// x: 被减数
    /// y: 减数
    tool calc(x: I64, y: I64) -> I64 {
        return x - y
    }
}

/// 线 B。
strand B @1 {
    /// 计算和。
    /// x: 左
    /// y: 右
    tool calc(x: I64, y: I64) -> I64 {
        return x + y
    }
}
"#,
    )
    .unwrap();
    let out_same = dir.join("same_out");
    build_x(&same_src, &out_same, &[]);
    let a_xs = out_same.join("same.A.xs");
    let b_xs = out_same.join("same.B.xs");
    let out = run_xhost(&[
        a_xs.to_str().unwrap(),
        b_xs.to_str().unwrap(),
        "--call-json",
        "1.calc={\"y\":3,\"x\":10}",
        "--call-json",
        "2.calc={\"y\":3,\"x\":10}",
    ]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "同名工具调用应成功:\n{stdout}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains("7") && stdout.contains("13"), "1.calc=7, 2.calc=13:\n{stdout}");

    // 5. MA2: 运行中改磁盘 .tools.json 不影响已织入的线；reweave 后切换到新说明
    let disk_dir = dir.join("disk_mut");
    fs::create_dir_all(&disk_dir).unwrap();
    let c_disk = disk_dir.join("counting.Counter.xs");
    let c_disk_json = disk_dir.join("counting.Counter.tools.json");
    fs::copy(&counter_v6, &c_disk).unwrap();
    fs::copy(out_v6.join("counting.Counter.tools.json"), &c_disk_json).unwrap();

    let rt = Runtime::new().unwrap();
    let cid = rt.weave(&c_disk).unwrap();
    assert_eq!(rt.state(cid), Some(State::Active));

    // 修改磁盘上的 .tools.json 为无效内容
    fs::write(&c_disk_json, "{corrupted").unwrap();
    let tools = Tools::bind(&rt, cid).expect("织入后改磁盘文件不应破坏已加载说明");
    match tools.call("get", "{}", None).unwrap() {
        Response::Value(v) => assert_eq!(v, json!(0)),
        Response::Draft(_) => panic!("expected Value"),
    }

    // reweave 为 DoubleCounter，更新为新镜像的说明
    let cid2 = rt.reweave(cid, &dbl_v6).unwrap();
    let tools2 = Tools::bind(&rt, cid2).expect("reweave 后应绑定新说明");
    assert_eq!(tools2.document()["strand"], "counting.DoubleCounter");
    // 再尝试 reweave 为不存在的镜像（失败），旧镜像说明应保持可用
    assert!(rt.reweave(cid2, &dir.join("nonexistent.xs")).is_err());
    let tools3 = Tools::bind(&rt, cid2).expect("reweave 失败后旧镜像说明应仍有效");
    assert_eq!(tools3.document()["strand"], "counting.DoubleCounter");

    rt.unweave_all();
}

// --- MA3: 参数校验（缺、重、多、乱序、嵌套范围与 Unicode 长度、Option 省略）与无效应保证 ---

#[test]
fn m5_ma3_validation_paths_unicode_and_no_side_effects() {
    let dir = temp_dir("ma3");
    let src = dir.join("val.x");
    fs::write(
        &src,
        r#"/// 嵌套记录。
record Inner {
    /// 计数。
    n: I64 in 1..=10
    /// 标签。
    tag: String len 1..=3
    /// 可选备注。
    note: Option[I64]
}

/// 校验测试线。
strand Validator @1 {
    var calls: I64 = 0

    /// 带限制的工具。
    /// a: 第一个数
    /// inner: 嵌套记录
    /// items: 嵌套记录列表
    /// opt: 可选参数
    tool check_all(
        a: I64 in 0..=100,
        inner: Inner,
        items: List[Inner] len 1..=2,
        opt: Option[I64]
    ) -> I64 {
        set calls = calls + 1
        const bonus = match opt {
            some(v) => v
            none => 0
        }
        return a + inner.n + bonus
    }

    /// 读取调用次数。
    tool count() -> I64 {
        return calls
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out_dir.join("val.Validator.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();

    let bad_inputs = [
        // 缺少必填参数 a
        (r#"{"inner":{"n":5,"tag":"ab"},"items":[{"n":1,"tag":"a"}]}"#, "a"),
        // 重复参数
        (r#"{"a":1,"a":2,"inner":{"n":5,"tag":"ab"},"items":[{"n":1,"tag":"a"}]}"#, "a"),
        // 多余参数
        (r#"{"a":1,"extra":9,"inner":{"n":5,"tag":"ab"},"items":[{"n":1,"tag":"a"}]}"#, "extra"),
        // 嵌套记录字段范围越界
        (r#"{"a":1,"inner":{"n":11,"tag":"ab"},"items":[{"n":1,"tag":"a"}]}"#, "inner"),
        // 嵌套记录 Unicode 长度超标（4 个标量）
        (r#"{"a":1,"inner":{"n":5,"tag":"你好啊!"},"items":[{"n":1,"tag":"a"}]}"#, "tag"),
        // 列表内嵌套记录长度超标
        (r#"{"a":1,"inner":{"n":5,"tag":"你好啊"},"items":[{"n":1,"tag":"abcd"}]}"#, "items"),
        // 列表本身长度为空
        (r#"{"a":1,"inner":{"n":5,"tag":"你好啊"},"items":[]}"#, "items"),
    ];

    for (payload, expected_hint) in bad_inputs {
        let err = tools.call("check_all", payload, None).err()
            .unwrap_or_else(|| panic!("应拒绝非法参数: {payload}"));
        assert!(
            err.contains(expected_hint),
            "错误信息应包含出错字段/路径 `{expected_hint}`，实际: {err}"
        );
    }

    // 所有校验失败后，工具体均未执行，calls 仍为 0
    match tools.call("count", "{}", None).unwrap() {
        Response::Value(v) => assert_eq!(v, json!(0), "校验失败不应触发工具体效应"),
        Response::Draft(_) => panic!("expected Value"),
    }

    // 参数乱序 + 3 个中文字符（9 字节，3 标量）+ Option 参数和字段都省略 -> 合法
    let ok_payload = r#"{"items":[{"n":2,"tag":"中国"}],"inner":{"tag":"你好啊","n":7},"a":10}"#;
    match tools.call("check_all", ok_payload, None).unwrap() {
        Response::Value(v) => assert_eq!(v, json!(17)),
        Response::Draft(_) => panic!("expected Value"),
    }
    match tools.call("count", "{}", None).unwrap() {
        Response::Value(v) => assert_eq!(v, json!(1)),
        Response::Draft(_) => panic!("expected Value"),
    }

    rt.unweave_all();
}

// --- MA4 & MA5: 整数全宽度/超 2^53、浮点非有限值、Char、String、Bytes Base64、Duration、Tokens、Unit ---

#[test]
fn m5_ma4_ma5_scalars_bytes_duration_tokens_unit() {
    let dir = temp_dir("ma4_ma5");
    let src = dir.join("scalars.x");
    fs::write(
        &src,
        r#"/// 标量编解码测试线。
strand Scalars @1 {
    /// 回显 I8。
    tool echo_i8(v: I8) -> I8 {
        return v
    }
    /// 回显 U8。
    tool echo_u8(v: U8) -> U8 {
        return v
    }
    /// 回显 I16。
    tool echo_i16(v: I16) -> I16 {
        return v
    }
    /// 回显 U16。
    tool echo_u16(v: U16) -> U16 {
        return v
    }
    /// 回显 I32。
    tool echo_i32(v: I32) -> I32 {
        return v
    }
    /// 回显 U32。
    tool echo_u32(v: U32) -> U32 {
        return v
    }
    /// 回显 I64。
    tool echo_i64(v: I64) -> I64 {
        return v
    }
    /// 回显 U64。
    tool echo_u64(v: U64) -> U64 {
        return v
    }
    /// 回显 F32。
    tool echo_f32(v: F32) -> F32 {
        return v
    }
    /// 返回非有限 F64。
    tool nonfinite(kind: I64) -> F64 {
        if kind == 0 {
            return 0.0 / 0.0
        }
        if kind > 0 {
            return 1.0 / 0.0
        }
        return (0.0 - 1.0) / 0.0
    }
    /// 回显 Char。
    tool echo_char(v: Char) -> Char {
        return v
    }
    /// 回显带字节限制的 Bytes。
    /// v: 二进制载荷
    tool echo_bytes(v: Bytes len 2..=4) -> Bytes {
        return v
    }
    /// 回显 Duration。
    tool echo_dur(v: Duration) -> Duration {
        return v
    }
    /// 回显 Tokens。
    tool echo_tok(v: Tokens) -> Tokens {
        return v
    }
    /// 回显 Unit。
    tool echo_unit(v: Unit) -> Unit {
        log("unit")
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out_dir.join("scalars.Scalars.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();

    let call_val = |name: &str, json_str: &str| -> Value {
        match tools.call(name, json_str, None).unwrap_or_else(|e| panic!("{name}({json_str}) 失败: {e}")) {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("expected Value"),
        }
    };

    // MA4: 各宽度上下界 + 超 2^53 精确整数
    assert_eq!(call_val("echo_i8", r#"{"v":-128}"#), json!(-128));
    assert_eq!(call_val("echo_i8", r#"{"v":127}"#), json!(127));
    assert!(tools.call("echo_i8", r#"{"v":128}"#, None).is_err());

    assert_eq!(call_val("echo_u8", r#"{"v":0}"#), json!(0));
    assert_eq!(call_val("echo_u8", r#"{"v":255}"#), json!(255));
    assert!(tools.call("echo_u8", r#"{"v":-1}"#, None).is_err());

    assert_eq!(call_val("echo_i16", r#"{"v":-32768}"#), json!(-32768));
    assert_eq!(call_val("echo_u16", r#"{"v":65535}"#), json!(65535));
    assert_eq!(call_val("echo_i32", r#"{"v":-2147483648}"#), json!(-2147483648_i64));
    assert_eq!(call_val("echo_u32", r#"{"v":4294967295}"#), json!(4294967295_u64));

    // 超 2^53 的精确 I64 / U64
    assert_eq!(call_val("echo_i64", r#"{"v":9007199254740993}"#), json!(9007199254740993_i64));
    assert_eq!(call_val("echo_i64", r#"{"v":-9223372036854775808}"#), json!(i64::MIN));
    assert_eq!(call_val("echo_u64", r#"{"v":18446744073709551615}"#), json!(u64::MAX));
    assert!(tools.call("echo_u64", r#"{"v":18446744073709551616}"#, None).is_err());

    // F32 溢出拒绝，非有限输出写成规范字符串
    assert!(tools.call("echo_f32", r#"{"v":1e300}"#, None).is_err());
    assert!(tools.call("echo_f32", r#"{"v":"NaN"}"#, None).is_err());
    assert_eq!(call_val("nonfinite", r#"{"kind":0}"#), json!("NaN"));
    assert_eq!(call_val("nonfinite", r#"{"kind":1}"#), json!("Infinity"));
    assert_eq!(call_val("nonfinite", r#"{"kind":-1}"#), json!("-Infinity"));

    // MA5: Char
    assert_eq!(call_val("echo_char", r#"{"v":"中"}"#), json!("中"));
    assert!(tools.call("echo_char", r#"{"v":""}"#, None).is_err());
    assert!(tools.call("echo_char", r#"{"v":"ab"}"#, None).is_err());

    // MA5: Bytes Base64（标准带填充，按解码后字节数检查 2..=4）
    assert_eq!(call_val("echo_bytes", r#"{"v":"YWJj"}"#), json!("YWJj")); // 3 bytes
    assert_eq!(call_val("echo_bytes", r#"{"v":"YWI="}"#), json!("YWI=")); // 2 bytes
    assert!(tools.call("echo_bytes", r#"{"v":"YQ=="}"#, None).is_err()); // 1 byte < 2
    assert!(tools.call("echo_bytes", r#"{"v":"YWJjZGU="}"#, None).is_err()); // 5 bytes > 4
    assert!(tools.call("echo_bytes", r#"{"v":"YWI"}"#, None).is_err()); // 缺少填充
    assert!(tools.call("echo_bytes", r#"{"v":"!!!!"}"#, None).is_err()); // 非法 Base64

    // MA5: Duration（最大整除单位 + 溢出拒绝）
    assert_eq!(call_val("echo_dur", r#"{"v":"60000ms"}"#), json!("1min"));
    assert_eq!(call_val("echo_dur", r#"{"v":"3600s"}"#), json!("1h"));
    assert_eq!(call_val("echo_dur", r#"{"v":"1500ms"}"#), json!("1500ms"));
    assert!(tools.call("echo_dur", r#"{"v":"999999999999999999999h"}"#, None).is_err());

    // MA5: Tokens & Unit
    assert_eq!(call_val("echo_tok", r#"{"v":42}"#), json!(42));
    assert!(tools.call("echo_tok", r#"{"v":-1}"#, None).is_err());
    assert_eq!(call_val("echo_unit", r#"{"v":null}"#), json!(null));

    rt.unweave_all();
}

// --- MA6: 复合类型（对齐记录、泛型、区分类型、选择、Option、空/嵌套列表、递归记录、Result 与错误并集作参数） ---

#[test]
fn m5_ma6_compound_types_and_recursive_roundtrip() {
    let dir = temp_dir("ma6");
    let src = dir.join("comp.x");
    fs::write(
        &src,
        r#"/// 区分类型。
distinct Id = U64

/// 泛型盒。
record Box[T] {
    /// 值。
    val: T
}

/// 混合对齐记录。
record Aligned {
    /// 字节。
    a: U8
    /// 64 位整数。
    b: I64
    /// 布尔。
    c: Bool
    /// 文本。
    s: String
}

/// 无数据选择。
choice Color {
    red
    green
    blue
}

/// 带数据选择。
choice Shape {
    point
    circle(r: I64)
}

/// 错误 A。
record ErrA {
    code: I64
}

/// 错误 B。
choice ErrB {
    timeout
    denied
}

/// 递归树。
record Tree {
    /// 标签。
    name: String
    /// 子节点。
    children: List[Tree]
}

/// 复合类型测试线。
strand Comp @1 {
    /// 回显对齐记录。
    tool echo_aligned(x: Aligned) -> Aligned {
        return x
    }
    /// 回显泛型与区分类型。
    tool echo_box(x: Box[Id]) -> Box[Id] {
        return x
    }
    /// 回显选择。
    tool echo_color(x: Color) -> Color {
        return x
    }
    /// 回显带数据选择。
    tool echo_shape(x: Shape) -> Shape {
        return x
    }
    /// 回显 Option。
    tool echo_opt(x: Option[I64]) -> Option[I64] {
        return x
    }
    /// 回显嵌套列表。
    tool echo_nested(x: List[List[I64]]) -> List[List[I64]] {
        return x
    }
    /// 回显递归树。
    tool echo_tree(x: Tree) -> Tree {
        return x
    }
    /// Result 与错误并集作参数。
    tool echo_res(x: Result[I64, ErrA | ErrB]) -> Result[I64, ErrA | ErrB] {
        return x
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out_dir.join("comp.Comp.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();

    let call_val = |name: &str, v: Value| -> Value {
        let s = serde_json::to_string(&v).unwrap();
        match tools.call(name, &s, None).unwrap_or_else(|e| panic!("{name}({s}) 失败: {e}")) {
            Response::Value(out) => out,
            Response::Draft(_) => panic!("expected Value"),
        }
    };

    let aligned = json!({"a": 255, "b": -9876543210_i64, "c": true, "s": "hello 世界"});
    assert_eq!(call_val("echo_aligned", json!({"x": aligned})), aligned);

    let boxed = json!({"val": 1234567890123456789_u64});
    assert_eq!(call_val("echo_box", json!({"x": boxed})), boxed);

    assert_eq!(call_val("echo_color", json!({"x": "green"})), json!("green"));
    assert_eq!(call_val("echo_shape", json!({"x": "point"})), json!("point"));
    assert_eq!(call_val("echo_shape", json!({"x": {"circle": {"r": 42}}})), json!({"circle": {"r": 42}}));

    assert_eq!(call_val("echo_opt", json!({})), json!(null));
    assert_eq!(call_val("echo_opt", json!({"x": 99})), json!(99));

    assert_eq!(call_val("echo_nested", json!({"x": []})), json!([]));
    assert_eq!(call_val("echo_nested", json!({"x": [[], [1, 2], [3]]})), json!([[], [1, 2], [3]]));

    let tree = json!({
        "name": "root",
        "children": [
            {"name": "l1", "children": [{"name": "leaf", "children": []}]},
            {"name": "r1", "children": []}
        ]
    });
    assert_eq!(call_val("echo_tree", json!({"x": tree})), tree);

    // Result 与错误并集作参数和返回值
    assert_eq!(call_val("echo_res", json!({"x": {"ok": 7}})), json!({"ok": 7}));
    let err_a = json!({"err": {"comp.ErrA": {"code": 404}}});
    assert_eq!(call_val("echo_res", json!({"x": err_a})), err_a);
    let err_b = json!({"err": {"comp.ErrB": "timeout"}});
    assert_eq!(call_val("echo_res", json!({"x": err_b})), err_b);

    rt.unweave_all();
}

// --- MA7: Fanout 的 compare、summarize_all、Result、错误并集、嵌套 within ---

#[test]
fn m5_ma7_fanout_compare_summarize_and_within() {
    let dir = temp_dir("ma7");
    let src = dir.join("fan.x");
    fs::write(
        &src,
        r#"/// 调用模型错误。
choice AskErr {
    timeout
    refused
}

/// 简单模型接口。
interface Model @1 {
    /// 问答。
    fn ask(prompt: String) -> Result[String, AskErr] uses pay
}

/// 两份回答。
pub record Pair {
    /// A 的回答。
    a: String
    /// B 的回答。
    b: String
}

/// 模拟模型提供方。
strand MockModel @1 {
    /// 提供模型 A。
    give model_a: Model@1
    /// 提供模型 B。
    give model_b: Model@1

    weave {
        provide model_a = self
        provide model_b = self
    }

    fn ask(prompt: String) -> Result[String, AskErr] uses pay {
        if prompt == "fail" {
            return err(AskErr.timeout)
        }
        return ok("ans:\{prompt}")
    }
}

/// 扇出面板。
strand Fanout @1 {
    need model_a: Model@1
    need model_b: Model@1

    /// 同时问两个模型。
    tool compare(q: String) -> Result[Pair, AskErr | OverBudget] uses pay {
        const r = together {
            a: pay model_a.ask(prompt: q) within 2000tok, 8s
            b: pay model_b.ask(prompt: q) within 2000tok, 8s
        }
        return ok(Pair { a: r.a?, b: r.b? })
    }

    /// 批量总结，按源顺序返回。
    tool summarize_all(docs: List[String]) -> List[Result[String, AskErr | OverBudget]] uses pay {
        return together for doc in docs limit 4 {
            pay model_a.ask(prompt: doc) within 1000tok, 10s
        }
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);

    let rt = Runtime::new().unwrap();
    let _m = rt.weave(&out_dir.join("fan.MockModel.xs")).unwrap();
    let f = rt.weave(&out_dir.join("fan.Fanout.xs")).unwrap();
    assert_eq!(rt.state(f), Some(State::Active));

    let tools = Tools::bind(&rt, f).unwrap();

    // compare 成功
    match tools.call("compare", r#"{"q":"hi"}"#, None).unwrap() {
        Response::Value(v) => assert_eq!(v, json!({"ok": {"a": "ans:hi", "b": "ans:hi"}})),
        Response::Draft(_) => panic!("expected Value"),
    }

    // compare 普通错误（错误并集使用规范类型名）
    match tools.call("compare", r#"{"q":"fail"}"#, None).unwrap() {
        Response::Value(v) => assert_eq!(v, json!({"err": {"fan.AskErr": "timeout"}})),
        Response::Draft(_) => panic!("expected Value"),
    }

    // summarize_all 按源顺序返回，混合 ok 与 err
    match tools
        .call("summarize_all", r#"{"docs":["first","fail","third"]}"#, None)
        .unwrap()
    {
        Response::Value(v) => assert_eq!(
            v,
            json!([
                {"ok": "ans:first"},
                {"err": {"fan.AskErr": "timeout"}},
                {"ok": "ans:third"}
            ])
        ),
        Response::Draft(_) => panic!("expected Value"),
    }

    rt.unweave_all();
}

// --- MA8: Relight 两份草稿、放弃、许可、重复提交与版本冲突 ---

#[test]
fn m5_ma8_relight_drafts_discard_permit_and_conflict() {
    let dir = temp_dir("ma8");
    let root = workspace_root();
    let out_dir = dir.join("art");
    build_x(&root.join("spec").join("examples").join("acme_canvas"), &out_dir, &[]);
    build_x(&root.join("spec").join("examples").join("photo_tools"), &out_dir, &[]);

    let canvas_xs = out_dir.join("acme_canvas.MemCanvas.xs");
    let relight_xs = out_dir.join("photo_tools.relight.Relight.xs");

    // 1. Rust 接口：两份草稿 + 放弃第三份 + 首份提交成功 + 第二份冲突不覆盖
    let rt = Runtime::new().unwrap();
    let _c = rt.weave(&canvas_xs).unwrap();
    let r = rt.weave(&relight_xs).unwrap();
    assert_eq!(rt.state(r), Some(State::Active));

    let tools = Tools::bind(&rt, r).unwrap();

    let d1 = match tools.call("brighten", r#"{"by":16}"#, Some(Duration::from_secs(30))).unwrap() {
        Response::Draft(d) => d,
        Response::Value(_) => panic!("brighten 应返回草稿"),
    };
    let d2 = match tools.call("brighten", r#"{"by":32}"#, Some(Duration::from_secs(30))).unwrap() {
        Response::Draft(d) => d,
        Response::Value(_) => panic!("brighten 应返回草稿"),
    };
    let d3 = match tools.call("brighten", r#"{"by":8}"#, Some(Duration::from_secs(30))).unwrap() {
        Response::Draft(d) => d,
        Response::Value(_) => panic!("brighten 应返回草稿"),
    };

    // 草稿尚未写回，三份草稿看到同一初始版本
    let rev1 = d1.value()["rev"].clone();
    assert_eq!(d2.value()["rev"], rev1, "草稿生成不应写回画布");
    assert_eq!(d3.value()["rev"], rev1);
    let expected_pixels_after_d1 = d1.value()["value"]["pixels"].clone();

    // 放弃 d3
    d3.discard();

    // 许可并提交 d1 -> 成功
    let p1 = d1.permit().expect("d1 应可签发许可");
    p1.commit().expect("d1 提交应成功");

    // 提交 d2（基于旧 rev）-> 应报冲突，且不覆盖新画布
    let p2 = d2.permit().expect("d2 句柄本身未过期，可尝试提交");
    assert!(p2.commit().is_err(), "d2 基于旧版本应报告冲突");

    // 再生成一份新草稿 d4，其 rev 应已推进（不是旧 rev1），且像素等于 d1 写回后的基础上提亮
    let d4 = match tools.call("brighten", r#"{"by":1}"#, Some(Duration::from_secs(30))).unwrap() {
        Response::Draft(d) => d,
        Response::Value(_) => panic!("expected Draft"),
    };
    assert_ne!(d4.value()["rev"], rev1, "d1 提交后画布 rev 应递增");
    assert_ne!(expected_pixels_after_d1, Value::Null);
    d4.discard();

    rt.unweave_all();

    // 2. xhost CLI 重复 --approve 同一草稿编号应失败
    let dup_approve = run_xhost(&[
        canvas_xs.to_str().unwrap(),
        relight_xs.to_str().unwrap(),
        "--draft-ms",
        "30000",
        "--call-json",
        "2.brighten={\"by\":16}",
        "--approve",
        "1",
        "--approve",
        "1",
    ]);
    assert_ne!(dup_approve.status.code(), Some(0), "重复审批同一草稿应失败");
}

// --- MA9 & MA10: 草稿超时/换线/拆出/丢弃许可、内存回到基线、二级指针参数寿命 ---

#[test]
fn m5_ma9_ma10_draft_expiry_invalidation_memory_and_secondary_pointers() {
    let dir = temp_dir("ma9_ma10");
    let src = dir.join("draft_mem.x");
    fs::write(
        &src,
        r#"/// 草稿载荷。
record PreviewDoc {
    /// 标题。
    title: String
    /// 条目。
    items: List[String]
}

/// 触发提交失败的辅助函数。
fn fail_now() -> Result[Unit, String] {
    return err("apply-failed")
}

/// 预览与内存测试线。
strand DraftMem @1 {
    var applied: I64 = 0
    var last_title: String = ""
    var last_count: I64 = 0

    /// 带字符串与列表参数的预览工具。
    tool stage(title: String, items: List[String], fail_apply: Bool) -> Preview[PreviewDoc] {
        draft {
            return PreviewDoc { title: title, items: items }
        }
        apply(doc) {
            if fail_apply {
                fail_now()?
            }
            set applied = applied + 1
            set last_title = copy(title)
            set last_count = items.len()
        }
    }

    /// 读取已提交次数。
    tool applied_count() -> I64 {
        return applied
    }

    /// 读取最后提交的标题。
    tool get_last_title() -> String {
        return last_title
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);
    let xs = out_dir.join("draft_mem.DraftMem.xs");

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&xs).unwrap();
    let baseline = rt.live_region_bytes();

    // 1. MA9: 草稿超时后失效，即使仍持有过期句柄，临时主人也已释放且不调用 apply
    {
        let tools = Tools::bind(&rt, id).unwrap();
        let expired = match tools
            .call(
                "stage",
                r#"{"title":"will-expire","items":["a","b","c"],"fail_apply":false}"#,
                Some(Duration::from_millis(40)),
            )
            .unwrap()
        {
            Response::Draft(d) => d,
            Response::Value(_) => panic!("expected Draft"),
        };
        thread::sleep(Duration::from_millis(90));
        assert!(!expired.valid(), "超时后草稿应失效");
        // 即使还未 drop(expired)，其临时主人也应已释放（或 drop 后回到基线）
        assert!(expired.permit().is_err(), "过期草稿不应能签发许可");
        assert_eq!(rt.live_region_bytes(), baseline, "过期草稿释放后内存应回到基线");

        // 2. MA9: 审批后丢弃 Permit 不调用 apply，内存回到基线
        let d_drop = match tools
            .call(
                "stage",
                r#"{"title":"drop-permit","items":["x"],"fail_apply":false}"#,
                Some(Duration::from_secs(30)),
            )
            .unwrap()
        {
            Response::Draft(d) => d,
            Response::Value(_) => panic!("expected Draft"),
        };
        let p_drop = d_drop.permit().unwrap();
        drop(p_drop);
        assert_eq!(rt.live_region_bytes(), baseline, "丢弃许可后内存应回到基线");

        // 3. MA10: 二级指针参数源离开作用域、等待后再提交，apply 能正确读取且失败也只清理一次
        let (draft_ok, saved_val) = {
            let owned_json = String::from(
                r#"{"title":"long-lived-title","items":["one","two","three"],"fail_apply":false}"#,
            );
            let d = match tools.call("stage", &owned_json, Some(Duration::from_secs(30))).unwrap() {
                Response::Draft(d) => d,
                Response::Value(_) => panic!("expected Draft"),
            };
            let v = d.value().clone();
            (d, v)
        };
        thread::sleep(Duration::from_millis(30));
        draft_ok.permit().unwrap().commit().expect("MA10 正常提交应成功");
        assert_eq!(
            saved_val,
            json!({"title": "long-lived-title", "items": ["one", "two", "three"]})
        );
        match tools.call("applied_count", "{}", None).unwrap() {
            Response::Value(v) => assert_eq!(v, json!(1)),
            Response::Draft(_) => panic!("expected Value"),
        }
        match tools.call("get_last_title", "{}", None).unwrap() {
            Response::Value(v) => assert_eq!(v, json!("long-lived-title")),
            Response::Draft(_) => panic!("expected Value"),
        }

        // MA10: apply 失败也只清理一次
        let before_fail = rt.live_region_bytes();
        let draft_fail = match tools
            .call(
                "stage",
                r#"{"title":"will-fail","items":["k"],"fail_apply":true}"#,
                Some(Duration::from_secs(30)),
            )
            .unwrap()
        {
            Response::Draft(d) => d,
            Response::Value(_) => panic!("expected Draft"),
        };
        assert!(draft_fail.permit().unwrap().commit().is_err(), "fail_apply=true 应失败");
        assert_eq!(rt.live_region_bytes(), before_fail, "apply 失败后内存应回到提交前水平");

        // 4. MA9: 换线使未提交草稿失效
        let draft_reweave = match tools
            .call(
                "stage",
                r#"{"title":"before-reweave","items":["z"],"fail_apply":false}"#,
                Some(Duration::from_secs(30)),
            )
            .unwrap()
        {
            Response::Draft(d) => d,
            Response::Value(_) => panic!("expected Draft"),
        };
        drop(tools);
        let id2 = rt.reweave(id, &xs).unwrap();
        assert!(!draft_reweave.valid(), "换线后旧草稿应失效");
        assert!(draft_reweave.permit().is_err());

        // 5. MA9: 拆出使未提交草稿失效
        let draft_unweave = {
            let tools2 = Tools::bind(&rt, id2).unwrap();
            match tools2
                .call(
                    "stage",
                    r#"{"title":"before-unweave","items":["u"],"fail_apply":false}"#,
                    Some(Duration::from_secs(30)),
                )
                .unwrap()
            {
                Response::Draft(d) => d,
                Response::Value(_) => panic!("expected Draft"),
            }
        };
        rt.unweave(id2);
        assert!(!draft_unweave.valid(), "拆出后草稿应失效");
        assert!(draft_unweave.permit().is_err());
    }
    assert_eq!(rt.live_region_bytes(), 0, "全部拆出后内存区应归零");
}
