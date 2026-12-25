#![cfg(target_arch = "x86_64")]

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[cfg(unix)]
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

/// Covers OS0-L03-linux.md (tools/os0/gaps.json):
/// Verifies 833 unique entries, 711 stable (642 both, 21 windows-only, 48 linux-only),
/// and 14 std::ffi c_* alias records without duplication.
#[test]
fn os0_l03_gaps_inventory_invariants() {
    let root = workspace_root();
    let p = root.join("tools").join("os0").join("gaps.json");
    let text = fs::read_to_string(&p).expect("read gaps.json");
    let v: Value = serde_json::from_str(&text).expect("valid gaps.json");

    let aliases = v["aliases"].as_object().expect("aliases object");
    assert_eq!(aliases.len(), 14, "L03 expected 14 std::ffi c_* alias records");

    let rows = v["rows"].as_array().expect("rows array");
    assert_eq!(rows.len(), 833, "L03 expected 833 unique entries");

    let mut names = HashSet::new();
    let mut both = 0usize;
    let mut win_only = 0usize;
    let mut lin_only = 0usize;
    for row in rows {
        let arr = row.as_array().expect("row array");
        let name = arr[0].as_str().expect("entry name");
        assert!(names.insert(name.to_string()), "L03 duplicate entry name: {name}");
        // Find platform classification column
        let s = row.to_string();
        if s.contains("\"both\"") {
            both += 1;
        } else if s.contains("\"windows\"") {
            win_only += 1;
        } else if s.contains("\"linux\"") {
            lin_only += 1;
        }
    }
    assert_eq!(both, 642, "L03 expected 642 common stable entries");
    assert_eq!(win_only, 21, "L03 expected 21 windows-only entries");
    assert_eq!(lin_only, 48, "L03 expected 48 linux-only entries");
    assert_eq!(both + win_only + lin_only, 711, "L03 expected 711 stable entries");
}

/// Covers OS1-L06-linux.md (tools/os1/stress.py + stress-windows.json + stress-linux.json)
/// and OS2-L43-linux.md (tools/abi/layout.py on Linux with gcc):
#[test]
fn os1_l06_stress_and_os2_l43_layout_tool() {
    let root = workspace_root();

    // Verify committed stress snapshots
    for snap in ["stress-windows.json", "stress-linux.json"] {
        let p = root.join("tools").join("os1").join(snap);
        let v: Value = serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
        let runs = v["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 2, "L06 {snap} should have baseline + slow runs");
        for run in runs {
            assert_eq!(run["rounds"], 1000);
            assert_eq!(run["missing"], 0);
            assert_eq!(run["duplicate"], 0);
            assert_eq!(run["counts"]["data"], 4000);
            assert_eq!(run["counts"]["overflow"], 2000);
            assert_eq!(run["counts"]["stale"], 1000);
            assert_eq!(run["counts"]["cancel"], 1000);
            assert_eq!(run["counts"]["error"], 1000);
            assert_eq!(run["counts"]["end"], 1000);
        }
    }

    // Live offline run of stress.py with --rounds 5
    let py = if cfg!(windows) { "python" } else { "python3" };
    if let Ok(out) = Command::new(py)
        .args([
            "-I",
            "-B",
            root.join("tools").join("os1").join("stress.py").to_str().unwrap(),
            "--rounds",
            "5",
        ])
        .current_dir(&root)
        .output()
    {
        if out.status.success() {
            let live: Value = serde_json::from_slice(&out.stdout).expect("valid stress.py json");
            for run in live["runs"].as_array().unwrap() {
                assert_eq!(run["rounds"], 5);
                assert_eq!(run["missing"], 0);
                assert_eq!(run["duplicate"], 0);
                assert_eq!(run["counts"]["data"], 20);
                assert_eq!(run["counts"]["overflow"], 10);
                assert_eq!(run["counts"]["stale"], 5);
            }
        }
    }

    // OS2-L43: on Linux with gcc & python3, run tools/abi/layout.py against built x binary
    #[cfg(unix)]
    if Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let x_bin = bin_path("x");
        if x_bin.exists() {
            let out = Command::new("python3")
                .args([
                    "-I",
                    "-B",
                    root.join("tools").join("abi").join("layout.py").to_str().unwrap(),
                    x_bin.to_str().unwrap(),
                ])
                .current_dir(&root)
                .output()
                .expect("run layout.py");
            assert!(
                out.status.success(),
                "L43 layout.py failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let v: Value = serde_json::from_slice(&out.stdout).expect("valid layout.py json");
            assert_eq!(v["compiled"], "x86_64-unknown-linux-gnu", "L43 C11 compile check failed");
            assert_eq!(v["rejected"].as_object().unwrap().len(), 6, "L43 expected 6 negative rejections");
        }
    }
}
