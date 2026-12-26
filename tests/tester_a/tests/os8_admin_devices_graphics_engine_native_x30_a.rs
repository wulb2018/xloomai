#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_agent::{Response, Tools};
use x_runtime::Runtime;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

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

fn python_bin() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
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

/// Covers X30-type-identity-claude.md (TI1, TI3, TI4) and OS8b-studio X0340 regression:
/// - TI1: `use std.json` + local `record Value` in tool signature passes; `List[json.Value]` fails X0409
/// - TI3: membrane layout with nested `Pair` (two `Part`s): offset 8 -> X0614, offset 16 -> ok, String -> X0612
/// - TI4: deep DAG of records (65 levels doubling each level) overflows u64 -> X0612 without exponential blowup
/// - X0340: `hold` where all paths return & nested `hold`/`if` in `match` arm pass; missing `else` fails X0340
#[test]
fn x30_type_identity_and_x0340_regression() {
    let root = workspace_root();
    let dir = temp_dir("x30_ti_x0340");

    let check_ok = |name: &str, src: &str| {
        let p = dir.join(format!("{name}.x"));
        fs::write(&p, src).unwrap();
        let o = run_x(&["check", p.to_str().unwrap()], &root);
        assert!(
            o.status.success(),
            "{name} expected ok, got:\n{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    };

    let check_err = |name: &str, code: &str, src: &str| {
        let p = dir.join(format!("{name}.x"));
        fs::write(&p, src).unwrap();
        let o = run_x(&["check", p.to_str().unwrap()], &root);
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(
            !o.status.success() && combined.contains(code),
            "{name} expected {code}, got status={:?}\n{combined}",
            o.status.code()
        );
    };

    // TI1: local Value vs std.json.Value
    check_ok(
        "ti1_local_value_ok",
        r#"use std.json

/// 本地值。
pub record Value {
    n: I64
}

/// 回显服务。
strand S @1 {
    /// 回显一个本地值。
    /// v: 输入值
    tool echo(v: Value) -> Value {
        const s = json.encode(json.Value.null)
        if s.len() > 0 {
            return v
        }
        return Value { n: 0 }
    }
}
"#,
    );

    check_err(
        "ti1_json_value_list_err",
        "X0409",
        r#"use std.json

/// 拒绝任意 JSON 值列表。
strand S @1 {
    /// 参数含 json.Value 列表。
    /// xs: 列表
    tool bad(xs: List[json.Value]) -> I64 {
        return xs.len()
    }
}
"#,
    );

    // TI3: membrane layout with nested Pair { left: Part, right: Part }
    check_err(
        "ti3_overlap_x0614",
        "X0614",
        r#"/// 局部。
pub record Part {
    v: I64
}

/// 一对。
pub record Pair {
    left: Part
    right: Part
}

/// 膜布局重叠。
membrane M @1 {
    from shared "demo"
    field pair: Pair at 0 read
    field tail: I64 at 8 read
}
"#,
    );

    check_ok(
        "ti3_valid_offset_16",
        r#"/// 局部。
pub record Part {
    v: I64
}

/// 一对。
pub record Pair {
    left: Part
    right: Part
}

/// 合法膜布局。
membrane M @1 {
    from shared "demo"
    field pair: Pair at 0 read
    field tail: I64 at 16 read
}
"#,
    );

    check_err(
        "ti3_string_x0612",
        "X0612",
        r#"/// 局部。
pub record Part {
    v: I64
}

/// 一对。
pub record Pair {
    left: Part
    right: Part
}

/// 膜含 String。
membrane M @1 {
    from shared "demo"
    field pair: Pair at 0 read
    field name: String at 16 read
}
"#,
    );

    // TI4: deep DAG (64 levels of doubling -> size > u64::MAX -> X0612 without hanging)
    let mut dag = String::from("/// 底层。\npub record L0 {\n    v: I64\n}\n");
    for i in 1..=63 {
        dag.push_str(&format!(
            "/// 层 {i}。\npub record L{i} {{\n    a: L{}\n    b: L{}\n}}\n",
            i - 1,
            i - 1
        ));
    }
    dag.push_str("/// 超限膜。\nmembrane Big @1 {\n    from shared \"demo\"\n    field root: L63 at 0 read\n}\n");
    check_err("ti4_deep_dag_overflow", "X0612", &dag);

    // X0340 regression: hold with full return and nested match/hold/if
    check_ok(
        "x0340_hold_and_match_ok",
        r#"/// 正常返回。
strand HoldOk @1 {
    var count: I64 = 0

    /// 所有分支都返回。
    /// flag: 开关
    tool pick(flag: Bool) -> I64 {
        hold {
            match flag {
                true => {
                    if count > 0 {
                        return count
                    } else {
                        return 1
                    }
                }
                false => {
                    return 2
                }
            }
        }
    }
}
"#,
    );

    check_err(
        "x0340_missing_else_err",
        "X0340",
        r#"/// 缺少 else。
strand HoldMissingElse @1 {
    var count: I64 = 0

    /// 缺少 else 导致可走到末尾。
    /// flag: 开关
    tool pick(flag: Bool) -> I64 {
        hold {
            if flag {
                return count
            }
        }
    }
}
"#,
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS8a-admin-claude.md (X30), OS8b-devices-claude.md (X31), OS8b-graphics-claude.md (X32):
/// - `service_monitor.x`, `peripherals.x`, `orbit.x` pass fmt --check, check, lower, build
#[test]
fn os8_admin_devices_graphics_examples() {
    let root = workspace_root();
    let dir = temp_dir("os8_examples");

    for name in ["service_monitor.x", "peripherals.x", "orbit.x"] {
        let p = root.join("spec/examples").join(name);
        let ps = p.to_str().unwrap();
        assert!(run_x(&["fmt", "--check", ps], &root).status.success(), "{name} fmt");
        assert!(run_x(&["check", ps], &root).status.success(), "{name} check");
        assert!(run_x(&["lower", ps], &root).status.success(), "{name} lower");
        let out_d = dir.join(name.replace('.', "_"));
        let b = run_x(&["build", "--out", out_d.to_str().unwrap(), ps], &root);
        assert!(
            b.status.success(),
            "{name} build failed:\n{}\n{}",
            String::from_utf8_lossy(&b.stdout),
            String::from_utf8_lossy(&b.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS8b-pulse-claude.md (X35), OS8b-studio-claude.md (X36), and OS8c-extensions-claude.md (X34):
/// - Builds `spec/engine/{replay,trails,recorder,studio,simulation}` offline & locked
/// - Executes `replay.Replay.xs` via `Runtime` + `Tools` verifying bounce physics (y=525, dy=-4, contacts=1, tick=1)
/// - Builds & runs `spec/extensions/toolbox` offline & locked
#[test]
fn os8_pulse_engine_and_extensions_packages() {
    let root = workspace_root();
    let dir = temp_dir("os8_engine_ext");

    let engine_out = dir.join("pulse");
    for pkg in ["replay", "trails", "recorder", "studio", "simulation"] {
        let pkg_dir = root.join("spec/engine").join(pkg);
        let b = run_x(
            &[
                "build",
                pkg_dir.to_str().unwrap(),
                "--offline",
                "--locked",
                "--out",
                engine_out.to_str().unwrap(),
            ],
            &root,
        );
        assert!(
            b.status.success(),
            "x build spec/engine/{pkg} failed:\n{}\n{}",
            String::from_utf8_lossy(&b.stdout),
            String::from_utf8_lossy(&b.stderr)
        );
    }

    // Run replay.Replay.xs simulate tool and verify deterministic paddle bounce
    let replay_xs = engine_out.join("replay.Replay.xs");
    assert!(replay_xs.exists(), "missing replay.Replay.xs");
    let wait = Duration::from_secs(5);
    let rt = Runtime::new().expect("Runtime::new");
    let id = rt.weave(&replay_xs).expect("weave replay.Replay.xs");
    assert!(rt.run_until(wait, |r| !r.has_pending()));
    let tools = Tools::bind(&rt, id).expect("Tools::bind");

    let args = serde_json::json!({
        "balls": [{ "x": 480, "y": 527, "dx": 0, "dy": 4 }],
        "inputs": [{ "sequence": 1, "elapsed_us": 16667, "direction": 0, "paused": false }]
    })
    .to_string();
    let resp = tools
        .call_within("simulate", &args, None, Some(wait))
        .expect("replay simulate");
    match resp {
        Response::Value(v) => {
            let w = &v["ok"];
            assert!(w.is_object(), "expected ok(World) from simulate, got: {v}");
            assert_eq!(w["balls"][0]["y"], 525, "expected bounce y=525: {w}");
            assert_eq!(w["balls"][0]["dy"], -4, "expected bounce dy=-4: {w}");
            assert_eq!(w["contacts"], 1, "expected contacts=1: {w}");
            assert_eq!(w["tick"], 1, "expected tick=1: {w}");
        }
        _ => panic!("expected Value from replay simulate"),
    }

    // X34: spec/extensions/toolbox offline locked build + run
    let ext_out = dir.join("toolbox");
    let tb_dir = root.join("spec/extensions/toolbox");
    let b_tb = run_x(
        &[
            "build",
            tb_dir.to_str().unwrap(),
            "--offline",
            "--locked",
            "--out",
            ext_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_tb.status.success(),
        "x build toolbox failed:\n{}\n{}",
        String::from_utf8_lossy(&b_tb.stdout),
        String::from_utf8_lossy(&b_tb.stderr)
    );
    let r_tb = run_x(
        &["run", tb_dir.to_str().unwrap(), "create", "--offline", "--locked"],
        &root,
    );
    assert!(
        r_tb.status.success(),
        "x run toolbox create failed:\n{}\n{}",
        String::from_utf8_lossy(&r_tb.stdout),
        String::from_utf8_lossy(&r_tb.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS8c-native-claude.md (X33), OS8d-minimal-claude.md (X37),
/// OS8e-boundary-claude.md (X38), and OS8-L37-L38-linux.md:
/// - `x native` on `threads.x` (Windows vs Linux target offsets & sizes)
/// - `x native` on `minimal.x` & `arena.x` (`x86_64-unknown-none`, with/without `--allocator caller`)
/// - Usage/target/allocator negative checks
/// - `tools/os8/targets.py` toolchain & kernel prereq probe
#[test]
fn os8_native_freestanding_boundary_and_targets_probe() {
    let root = workspace_root();

    // X33: threads.x on Windows & Linux targets
    let threads_x = root.join("spec/native-examples/threads.x");
    let win_out = run_x(
        &[
            "native",
            threads_x.to_str().unwrap(),
            "--target",
            "x86_64-pc-windows-msvc",
        ],
        &root,
    );
    assert!(
        win_out.status.success(),
        "x native threads.x windows failed:\n{}",
        String::from_utf8_lossy(&win_out.stderr)
    );
    let win_doc: serde_json::Value =
        serde_json::from_slice(&win_out.stdout).expect("parse windows native JSON");
    assert_eq!(win_doc["format"], "x-native-1");
    assert_eq!(win_doc["target"], "x86_64-pc-windows-msvc");
    assert_eq!(win_doc["unwind"], "forbidden");
    let pkt_win = &win_doc["records"][0];
    assert_eq!(pkt_win["name"], "Packet");
    assert_eq!(pkt_win["size"], 16);
    assert_eq!(pkt_win["fields"][0]["offset"], 0);
    assert_eq!(pkt_win["fields"][1]["offset"], 4);
    assert_eq!(pkt_win["fields"][2]["offset"], 8);

    let lin_out = run_x(
        &[
            "native",
            threads_x.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-gnu",
        ],
        &root,
    );
    assert!(
        lin_out.status.success(),
        "x native threads.x linux failed:\n{}",
        String::from_utf8_lossy(&lin_out.stderr)
    );
    let lin_doc: serde_json::Value =
        serde_json::from_slice(&lin_out.stdout).expect("parse linux native JSON");
    assert_eq!(lin_doc["format"], "x-native-1");
    assert_eq!(lin_doc["target"], "x86_64-unknown-linux-gnu");
    let pkt_lin = &lin_doc["records"][0];
    assert_eq!(pkt_lin["size"], 24);
    assert_eq!(pkt_lin["fields"][0]["offset"], 0);
    assert_eq!(pkt_lin["fields"][1]["offset"], 8);
    assert_eq!(pkt_lin["fields"][2]["offset"], 16);

    // X37: minimal.x freestanding (no heap)
    let minimal_x = root.join("spec/native-examples/minimal.x");
    let min_out = run_x(
        &[
            "native",
            minimal_x.to_str().unwrap(),
            "--target",
            "x86_64-unknown-none",
        ],
        &root,
    );
    assert!(
        min_out.status.success(),
        "x native minimal.x failed:\n{}",
        String::from_utf8_lossy(&min_out.stderr)
    );
    let min_doc: serde_json::Value =
        serde_json::from_slice(&min_out.stdout).expect("parse minimal native JSON");
    assert_eq!(min_doc["boot"]["stack_align"], 16);
    assert_eq!(min_doc["boot"]["red_zone"], false);
    assert_eq!(min_doc["boot"]["allocator"], "none");
    assert_eq!(min_doc["boot"]["host"], false);
    let rec0 = &min_doc["records"][0];
    assert_eq!(rec0["size"], 16);
    assert_eq!(rec0["fields"][0]["offset"], 0);
    assert_eq!(rec0["fields"][1]["offset"], 2);
    assert_eq!(rec0["fields"][2]["offset"], 4);
    assert_eq!(rec0["fields"][3]["offset"], 8);

    // X37: arena.x requires --allocator caller
    let arena_x = root.join("spec/native-examples/arena.x");
    let arena_no_alloc = run_x(
        &[
            "native",
            arena_x.to_str().unwrap(),
            "--target",
            "x86_64-unknown-none",
        ],
        &root,
    );
    assert_eq!(
        arena_no_alloc.status.code(),
        Some(1),
        "arena.x without --allocator caller must fail with exit 1"
    );

    let arena_ok = run_x(
        &[
            "native",
            arena_x.to_str().unwrap(),
            "--target",
            "x86_64-unknown-none",
            "--allocator",
            "caller",
        ],
        &root,
    );
    assert!(
        arena_ok.status.success(),
        "x native arena.x --allocator caller failed:\n{}",
        String::from_utf8_lossy(&arena_ok.stderr)
    );
    let arena_doc: serde_json::Value =
        serde_json::from_slice(&arena_ok.stdout).expect("parse arena native JSON");
    assert_eq!(arena_doc["boot"]["allocator"], "caller");
    assert_eq!(arena_doc["boot"]["host"], false);

    // X37/X38: unknown kernel target & invalid --allocator on hosted target exit 2
    let bad_target = run_x(
        &[
            "native",
            minimal_x.to_str().unwrap(),
            "--target",
            "x86_64-unknown-kernel-driver",
        ],
        &root,
    );
    assert_eq!(bad_target.status.code(), Some(2), "unknown target must exit 2");

    let bad_alloc_flag = run_x(
        &[
            "native",
            threads_x.to_str().unwrap(),
            "--target",
            "x86_64-pc-windows-msvc",
            "--allocator",
            "caller",
        ],
        &root,
    );
    assert_eq!(
        bad_alloc_flag.status.code(),
        Some(2),
        "--allocator caller on hosted target must exit 2"
    );

    // X38: spec/driver-boundary.md exists
    assert!(root.join("spec/driver-boundary.md").exists());

    // L37/L38: tools/os8/targets.py
    let tgt_out = Command::new(python_bin())
        .args(["-B", "tools/os8/targets.py"])
        .current_dir(&root)
        .output()
        .expect("failed to execute tools/os8/targets.py");
    assert!(
        tgt_out.status.success(),
        "tools/os8/targets.py failed:\n{}\n{}",
        String::from_utf8_lossy(&tgt_out.stdout),
        String::from_utf8_lossy(&tgt_out.stderr)
    );
    let tgt_doc: serde_json::Value =
        serde_json::from_slice(&tgt_out.stdout).expect("parse targets.py JSON");
    assert!(tgt_doc.is_object(), "expected JSON object from targets.py");
}
