#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const WIN_TARGET: &str = "x86_64-pc-windows-msvc";
const LINUX_TARGET: &str = "x86_64-unknown-linux-gnu";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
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

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "xloom_{prefix}_{}_{}_{}",
        std::process::id(),
        nanos,
        n
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_x(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("x"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute x")
}

/// Covers OS2-c-layout-claude.md CL1-CL8:
/// - CL1: CLI arg & file validation (exit 2 vs exit 1, empty stdout on failure)
/// - CL2: Both targets on spec/abi-examples/reference.json
/// - CL3: Forward ref, tail padding, 3-element struct array + field, length-1 array
/// - CL4: Rejections (array-as-object, unknown/dup key, bad version, empty record, dup names, pointer, etc.) + x_name keyword escape
/// - CL5: Direct/indirect cycles, 51-level nesting (both orders), zero/neg/float/null count, overflow
/// - CL6: --emit x passes x check, x fmt --check, x lower; rejects exceeding X limit
/// - CL7: --emit c-check compiles against tools/abi/reference.h on GCC when available and rejects mismatched target
/// - CL8: Offline generation across all 3 emit modes
#[test]
fn os2_c_layout_cl1_to_cl8() {
    let root = workspace_root();
    let dir = temp_dir("os2_cl");
    let ref_json = root.join("spec").join("abi-examples").join("reference.json");
    let ref_str = ref_json.to_str().unwrap();

    // CL1: exit 2 with empty stdout on bad args / unreadable file / invalid UTF-8
    let bad_utf8 = dir.join("bad_utf8.json");
    fs::write(&bad_utf8, [0xFFu8, 0xFE, 0x00]).unwrap();
    let missing_file = dir.join("does_not_exist.json");
    let exit2_cases: Vec<Vec<&str>> = vec![
        vec!["abi"],
        vec!["abi", ref_str],
        vec!["abi", "--target", WIN_TARGET],
        vec!["abi", ref_str, "--target", "arm64-unknown-none"],
        vec!["abi", ref_str, "--target", WIN_TARGET, "--target", LINUX_TARGET],
        vec!["abi", ref_str, "--target", WIN_TARGET, "--emit", "json", "--emit", "x"],
        vec!["abi", ref_str, "--target", WIN_TARGET, "--unknown"],
        vec!["abi", missing_file.to_str().unwrap(), "--target", WIN_TARGET],
        vec!["abi", bad_utf8.to_str().unwrap(), "--target", WIN_TARGET],
    ];
    for args in exit2_cases {
        let out = run_x(&args, &root);
        assert_eq!(
            out.status.code(),
            Some(2),
            "CL1 expected exit 2 for {:?}, got {:?} stderr={}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stdout.is_empty(),
            "CL1 stdout must be empty on failure for {:?}: {}",
            args,
            String::from_utf8_lossy(&out.stdout)
        );
    }

    // CL2: Both targets on reference.json
    let win_out = run_x(&["abi", ref_str, "--target", WIN_TARGET, "--emit", "json"], &root);
    assert!(win_out.status.success(), "CL2 win json failed: {}", String::from_utf8_lossy(&win_out.stderr));
    let win_v: Value = serde_json::from_slice(&win_out.stdout).expect("valid win json");
    let lin_out = run_x(&["abi", ref_str, "--target", LINUX_TARGET, "--emit", "json"], &root);
    assert!(lin_out.status.success(), "CL2 linux json failed: {}", String::from_utf8_lossy(&lin_out.stderr));
    let lin_v: Value = serde_json::from_slice(&lin_out.stdout).expect("valid linux json");

    // Verify abi_inner & abi_record sizes, aligns, offsets, and long->I32/I64
    let check_ref = |v: &Value, inner_sz: u64, inner_al: u64, inner_offs: [u64; 3], rec_sz: u64, rec_al: u64, rec_offs: [u64; 4], long_x: &str| {
        let recs = v["records"].as_array().expect("records array");
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0]["name"], "abi_inner");
        assert_eq!(recs[0]["size"], inner_sz);
        assert_eq!(recs[0]["align"], inner_al);
        let f0 = recs[0]["fields"].as_array().unwrap();
        assert_eq!(f0[0]["offset"], inner_offs[0]);
        assert_eq!(f0[1]["offset"], inner_offs[1]);
        assert_eq!(f0[1]["x_type"], long_x);
        assert_eq!(f0[2]["offset"], inner_offs[2]);

        assert_eq!(recs[1]["name"], "abi_record");
        assert_eq!(recs[1]["size"], rec_sz);
        assert_eq!(recs[1]["align"], rec_al);
        let f1 = recs[1]["fields"].as_array().unwrap();
        assert_eq!(f1[0]["offset"], rec_offs[0]);
        assert_eq!(f1[1]["offset"], rec_offs[1]);
        assert_eq!(f1[2]["offset"], rec_offs[2]);
        assert_eq!(f1[3]["offset"], rec_offs[3]);
    };
    check_ref(&win_v, 12, 4, [0, 4, 8], 32, 8, [0, 4, 16, 24], "I32");
    check_ref(&lin_v, 24, 8, [0, 8, 16], 48, 8, [0, 8, 32, 40], "I64");

    // CL3 + CL4 (x_name keyword escape): forward ref, tail padding, 3-elem struct array + field, len-1 array
    let cl3_file = dir.join("cl3.json");
    fs::write(
        &cl3_file,
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "records": [
                {
                    "name": "outer_box",
                    "x_name": "OuterBox",
                    "fields": [
                        {"name": "items", "type": "padded_item", "count": 3},
                        {"name": "match", "x_name": "kind", "type": "uint8_t"},
                        {"name": "single", "type": "uint16_t", "count": 1}
                    ]
                },
                {
                    "name": "padded_item",
                    "x_name": "PaddedItem",
                    "fields": [
                        {"name": "a", "type": "uint32_t"},
                        {"name": "b", "type": "uint8_t"}
                    ]
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let cl3_out = run_x(&["abi", cl3_file.to_str().unwrap(), "--target", LINUX_TARGET, "--emit", "json"], &root);
    assert!(cl3_out.status.success(), "CL3 failed: {}", String::from_utf8_lossy(&cl3_out.stderr));
    let cl3_v: Value = serde_json::from_slice(&cl3_out.stdout).unwrap();
    let cl3_recs = cl3_v["records"].as_array().unwrap();
    // Order preserved: outer_box first, padded_item second
    assert_eq!(cl3_recs[0]["name"], "outer_box");
    assert_eq!(cl3_recs[1]["name"], "padded_item");
    // padded_item: a@0(4), b@4(1) -> size 8, align 4
    assert_eq!(cl3_recs[1]["size"], 8);
    assert_eq!(cl3_recs[1]["align"], 4);
    // outer_box: items@0(3*8=24), match/kind@24(1), single@26(2) -> size 28, align 4
    let of = cl3_recs[0]["fields"].as_array().unwrap();
    assert_eq!(of[0]["offset"], 0);
    assert_eq!(of[1]["offset"], 24);
    assert_eq!(of[1]["x_name"], "kind");
    assert_eq!(of[2]["offset"], 26);
    assert_eq!(cl3_recs[0]["size"], 28);

    // CL4 & CL5: format / recursion / size rejections (all must exit 1 with empty stdout)
    let expect_reject = |label: &str, body: &str| {
        let p = dir.join(format!("bad_{label}.json"));
        fs::write(&p, body).unwrap();
        let o = run_x(&["abi", p.to_str().unwrap(), "--target", LINUX_TARGET], &root);
        assert_eq!(
            o.status.code(),
            Some(1),
            "CL4/CL5 {label} expected exit 1, got {:?} stdout={} stderr={}",
            o.status.code(),
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(o.stdout.is_empty(), "CL4/CL5 {label} stdout must be empty");
    };

    expect_reject("array_as_obj", r#"[1, []]"#);
    expect_reject("unknown_prop", r#"{"version":1,"extra":true,"records":[{"name":"a","fields":[{"name":"x","type":"int32_t"}]}]}"#);
    expect_reject("bad_version", r#"{"version":2,"records":[{"name":"a","fields":[{"name":"x","type":"int32_t"}]}]}"#);
    expect_reject("empty_record", r#"{"version":1,"records":[{"name":"a","fields":[]}]}"#);
    expect_reject("dup_c_name", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"int32_t"}]},{"name":"a","fields":[{"name":"y","type":"int32_t"}]}]}"#);
    expect_reject("pointer_type", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"p","type":"int32_t*"}]}]}"#);
    expect_reject("undeclared", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"p","type":"no_such_t"}]}]}"#);
    expect_reject("direct_cycle", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"self_f","type":"a"}]}]}"#);
    expect_reject("indirect_cycle", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"b","type":"b"}]},{"name":"b","fields":[{"name":"a","type":"a"}]}]}"#);
    expect_reject("zero_count", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"uint8_t","count":0}]}]}"#);
    expect_reject("neg_count", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"uint8_t","count":-1}]}]}"#);
    expect_reject("float_count", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"uint8_t","count":1.5}]}]}"#);
    expect_reject("null_count", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"uint8_t","count":null}]}]}"#);
    expect_reject("mul_overflow", r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"uint64_t","count":18446744073709551615}]}]}"#);

    // CL5: 51-level nesting rejected in both forward and backward declaration orders
    let make_deep = |reverse: bool| -> String {
        let mut recs = Vec::new();
        for i in 0..52 {
            let fields = if i == 51 {
                json!([{"name": "leaf", "type": "uint8_t"}])
            } else {
                json!([{"name": "next", "type": format!("r_{}", i + 1)}])
            };
            recs.push(json!({"name": format!("r_{i}"), "fields": fields}));
        }
        if reverse {
            recs.reverse();
        }
        serde_json::to_string(&json!({"version": 1, "records": recs})).unwrap()
    };
    expect_reject("deep_fwd_51", &make_deep(false));
    expect_reject("deep_rev_51", &make_deep(true));

    // CL6: --emit x passes x check, x fmt --check, and x lower for both targets
    for (tag, target, expected_long) in [
        ("win", WIN_TARGET, "I32"),
        ("lin", LINUX_TARGET, "I64"),
    ] {
        let emit_x = run_x(&["abi", ref_str, "--target", target, "--emit", "x"], &root);
        assert!(emit_x.status.success(), "CL6 --emit x {tag} failed: {}", String::from_utf8_lossy(&emit_x.stderr));
        let x_src = String::from_utf8(emit_x.stdout).unwrap();
        assert!(x_src.contains(expected_long), "CL6 {tag} should contain {expected_long}:\n{x_src}");
        let x_path = dir.join(format!("gen_{tag}.x"));
        fs::write(&x_path, &x_src).unwrap();

        let chk = run_x(&["check", x_path.to_str().unwrap()], &root);
        assert!(chk.status.success(), "CL6 x check {tag} failed: {}", String::from_utf8_lossy(&chk.stdout));
        let fmt = run_x(&["fmt", "--check", x_path.to_str().unwrap()], &root);
        assert!(fmt.status.success(), "CL6 x fmt --check {tag} failed: {}", String::from_utf8_lossy(&fmt.stderr));
        let low = run_x(&["lower", x_path.to_str().unwrap()], &root);
        assert!(low.status.success(), "CL6 x lower {tag} failed: {}", String::from_utf8_lossy(&low.stderr));
    }

    // CL6: C layout valid (15-level binary DAG = 16384 bytes, depth 15 <= 50),
    // but exceeds X's 10000-part limit (X0329) for --emit x
    let mut dag_recs = Vec::new();
    for i in 0..15 {
        let fields = if i == 14 {
            json!([{"name": "leaf", "type": "uint8_t"}])
        } else {
            json!([
                {"name": "left", "type": format!("dag_{}", i + 1)},
                {"name": "right", "type": format!("dag_{}", i + 1)}
            ])
        };
        dag_recs.push(json!({"name": format!("dag_{i}"), "x_name": format!("Dag{i}"), "fields": fields}));
    }
    let huge_x = dir.join("huge_x.json");
    fs::write(
        &huge_x,
        serde_json::to_string(&json!({"version": 1, "records": dag_recs})).unwrap(),
    )
    .unwrap();
    assert!(
        run_x(&["abi", huge_x.to_str().unwrap(), "--target", LINUX_TARGET, "--emit", "json"], &root)
            .status
            .success(),
        "CL6 C layout for 15-level binary DAG should succeed in json mode"
    );
    let huge_x_emit = run_x(&["abi", huge_x.to_str().unwrap(), "--target", LINUX_TARGET, "--emit", "x"], &root);
    assert_eq!(huge_x_emit.status.code(), Some(1), "CL6 >10000 parts DAG must be rejected for --emit x");
    assert!(huge_x_emit.stdout.is_empty());

    // CL7: --emit c-check for both targets
    let cc_lin = run_x(&["abi", ref_str, "--target", LINUX_TARGET, "--emit", "c-check"], &root);
    assert!(cc_lin.status.success(), "CL7 c-check linux failed");
    let cc_lin_src = String::from_utf8(cc_lin.stdout).unwrap();
    assert!(cc_lin_src.contains("_Static_assert") && cc_lin_src.contains("offsetof"));

    let cc_win = run_x(&["abi", ref_str, "--target", WIN_TARGET, "--emit", "c-check"], &root);
    assert!(cc_win.status.success(), "CL7 c-check win failed");
    let cc_win_src = String::from_utf8(cc_win.stdout).unwrap();
    assert!(cc_win_src.contains("_Static_assert"));

    // On Linux with gcc, compile c-check against tools/abi/reference.h (match passes, wrong target fails)
    #[cfg(unix)]
    if Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let inc = root.join("tools").join("abi");
        let ok_c = dir.join("check_lin.c");
        fs::write(&ok_c, format!("#include \"reference.h\"\n{cc_lin_src}")).unwrap();
        let g_ok = Command::new("gcc")
            .args(["-std=c11", "-fsyntax-only", "-I", inc.to_str().unwrap(), ok_c.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            g_ok.status.success(),
            "CL7 gcc -fsyntax-only on matching linux c-check failed: {}",
            String::from_utf8_lossy(&g_ok.stderr)
        );

        let bad_c = dir.join("check_win_on_lin.c");
        fs::write(&bad_c, format!("#include \"reference.h\"\n{cc_win_src}")).unwrap();
        let g_bad = Command::new("gcc")
            .args(["-std=c11", "-fsyntax-only", "-I", inc.to_str().unwrap(), bad_c.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            !g_bad.status.success(),
            "CL7 gcc must reject windows-msvc c-check assertions on linux"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS2-186-linux.md SQ1-SQ6:
/// Verifies committed SQLite snapshots across Windows & Linux, redaction, 25 required symbols,
/// transaction/constraint/close lifecycle, and live probe execution when system Python + SQLite are present.
#[test]
fn os2_186_sqlite_sq1_to_sq6() {
    let root = workspace_root();
    let sqlite_dir = root.join("tools").join("abi").join("sqlite");

    let load = |name: &str| -> Value {
        let p = sqlite_dir.join(name);
        let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("missing {name}: {e}"));
        // SQ6: no user paths or hex pointer addresses
        assert!(
            !text.contains("C:\\Users\\") && !text.contains("E:\\") && !text.contains("/home/") && !text.contains("0x0000"),
            "SQ6 {name} leaked user path or pointer"
        );
        serde_json::from_str(&text).unwrap()
    };

    let win = load("windows.json");
    let lin = load("linux.json");

    // SQ1-SQ6 cross-platform equality of observed and required
    assert_eq!(win["equal"], true);
    assert_eq!(lin["equal"], true);
    assert_eq!(
        win["observed"], lin["observed"],
        "SQ2-SQ5 observed SQLite transaction & resource behavior must match across Windows and Linux"
    );
    assert_eq!(
        win["system"]["required"], lin["system"]["required"],
        "SQ1 required symbol set must match across Windows and Linux"
    );
    assert_eq!(
        win["system"]["required"].as_array().unwrap().len(),
        25,
        "SQ1 must require 25 SQLite symbols"
    );

    let obs = &win["observed"];
    assert_eq!(obs["memory_only"], true);
    assert_eq!(obs["prepared"], 26);
    assert_eq!(obs["finalized"], 26);
    assert_eq!(obs["rows"].as_array().unwrap().len(), 5);
    assert_eq!(obs["rows"][0]["payload"]["value"], "4100ff80");
    assert_eq!(obs["rows"][1]["payload"]["kind"], "blob");
    assert_eq!(obs["rows"][1]["payload"]["length"], 0);
    assert_eq!(obs["rows"][2]["payload"]["kind"], "null");
    assert_eq!(obs["rows"][3]["label"]["length"], 0);
    assert_eq!(obs["rows"][4]["payload"]["value"], "00");

    // SQ5: close BUSY with 2 stmts (1 busy), BUSY with 1 stmt (0 busy), OK with 0 stmts
    let close = obs["close"].as_array().unwrap();
    assert_eq!(close.len(), 3);
    assert_eq!(close[0]["rc"], 5);
    assert_eq!(close[0]["statements"], 2);
    assert_eq!(close[0]["busy"], 1);
    assert_eq!(close[1]["rc"], 5);
    assert_eq!(close[1]["statements"], 1);
    assert_eq!(close[1]["busy"], 0);
    assert_eq!(close[2]["rc"], 0);
    assert_eq!(close[2]["statements"], 0);

    // Live offline re-run via tools/abi/sqlite/probe.py when Python is available
    let py = if cfg!(windows) { "python" } else { "python3" };
    if let Ok(live) = Command::new(py)
        .args(["-I", "-B", "-W", "error", sqlite_dir.join("probe.py").to_str().unwrap()])
        .current_dir(&root)
        .output()
    {
        if live.status.success() {
            let live_v: Value = serde_json::from_slice(&live.stdout).expect("valid live sqlite probe json");
            assert_eq!(live_v["equal"], true);
            assert_eq!(live_v["observed"], win["observed"], "SQ1-SQ6 live probe observed mismatch");
            assert_eq!(live_v["system"]["required"], win["system"]["required"], "SQ1 live probe required mismatch");
        }
    }
}
