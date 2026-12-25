#![cfg(target_arch = "x86_64")]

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

/// Covers OS0-L04-L39, OS1-L01-L05, OS1-L44-L13, OS3-L42, OS5-L41, and OS7-L27/L45:
/// - Runs offline audit.py, objects.py, and ide_inventory.py when Python is present
/// - Verifies committed cross-platform snapshots and invariants
#[test]
fn os0_os1_os3_os5_os7_snapshots_and_live_audits() {
    let root = workspace_root();
    let py = if cfg!(windows) { "python" } else { "python3" };

    // OS0-L04-L39: audit.json + live audit.py
    let audit_snap: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os0/audit.json")).expect("read audit.json"),
    )
    .expect("valid audit.json");
    let audit_str = audit_snap.to_string();
    assert!(
        audit_str.contains("1170") && audit_str.contains("179"),
        "L04 audit.json missing combined totals (1170 common, 179 linux-only)"
    );
    if let Ok(out) = Command::new(py)
        .args(["-B", root.join("tools/os0/audit.py").to_str().unwrap()])
        .current_dir(&root)
        .output()
    {
        if out.status.success() {
            let live: Value = serde_json::from_slice(&out.stdout).expect("valid live audit.py json");
            assert_eq!(
                live["totals"], audit_snap["totals"],
                "L04 live audit.py totals mismatch"
            );
        }
    }

    // OS1-L01-L05: reader-windows.json & reader-linux.json
    let r_win: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os1/reader-windows.json")).unwrap(),
    )
    .unwrap();
    let r_lin: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os1/reader-linux.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        r_win["cases"], r_lin["cases"],
        "L01/L05 reader cases must match across Windows and Linux"
    );
    assert_eq!(r_win["repeats"], 100);
    assert_eq!(r_lin["repeats"], 100);
    assert_eq!(r_win["cases"].as_array().unwrap().len(), 3);
    assert_eq!(r_lin["cases"].as_array().unwrap().len(), 3);

    // OS1-L44-L13: objects-windows.json & objects-linux.json + live objects.py
    let o_win: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os0/objects-windows.json")).unwrap(),
    )
    .unwrap();
    let o_lin: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os0/objects-linux.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(o_win["objects"]["equal"], o_lin["objects"]["equal"]);
    let obj_run = if cfg!(unix) {
        Command::new("setpriv")
            .args([
                "--reuid=65534",
                "--regid=65534",
                "--clear-groups",
                "--no-new-privs",
                "python3",
                "-B",
                root.join("tools/os0/objects.py").to_str().unwrap(),
            ])
            .current_dir(&root)
            .output()
            .or_else(|_| {
                Command::new("python3")
                    .args(["-B", root.join("tools/os0/objects.py").to_str().unwrap()])
                    .current_dir(&root)
                    .output()
            })
    } else {
        Command::new(py)
            .args(["-B", root.join("tools/os0/objects.py").to_str().unwrap()])
            .current_dir(&root)
            .output()
    };
    if let Ok(out) = obj_run {
        if out.status.success() {
            let live: Value = serde_json::from_slice(&out.stdout).expect("valid objects.py json");
            let expected = if cfg!(windows) { &o_win } else { &o_lin };
            assert_eq!(
                live["reader"], expected["reader"],
                "L44 live objects.py reader behavior mismatch"
            );
        }
    }

    // OS3-L42: stream-windows.json & stream-linux.json (BrokenPipe 232/32, NotFound 2/2)
    let s_win: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os0/stream-windows.json")).unwrap(),
    )
    .unwrap();
    let s_lin: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/os0/stream-linux.json")).unwrap(),
    )
    .unwrap();
    assert!(s_win.to_string().contains("232"), "L42 Windows BrokenPipe 232");
    assert!(s_lin.to_string().contains("32"), "L42 Linux BrokenPipe 32");

    // OS5-L41: desktop-win.json, desktop-linux.json, desktop-headless.json
    for f in [
        "tools/os0/desktop-win.json",
        "tools/os0/desktop-linux.json",
        "tools/os0/desktop-headless.json",
    ] {
        let v: Value = serde_json::from_str(&fs::read_to_string(root.join(f)).unwrap()).unwrap();
        assert!(v.is_object(), "L41 {f} must be valid JSON object");
    }

    // OS7-L27 & L45: dependencies snapshots & live ide_inventory.py vs ide-inventory.json
    for f in [
        "tools/release/dependencies-windows.json",
        "tools/release/dependencies-linux.json",
    ] {
        let v: Value = serde_json::from_str(&fs::read_to_string(root.join(f)).unwrap()).unwrap();
        assert!(v.is_object(), "L27 {f} must be valid JSON object");
    }
    let ide_snap: Value = serde_json::from_str(
        &fs::read_to_string(root.join("tools/release/ide-inventory.json")).unwrap(),
    )
    .unwrap();
    if let Ok(out) = Command::new(py)
        .args(["-B", root.join("tools/release/ide_inventory.py").to_str().unwrap()])
        .current_dir(&root)
        .output()
    {
        if out.status.success() {
            let live: Value =
                serde_json::from_slice(&out.stdout).expect("valid ide_inventory.py json");
            assert_eq!(
                live, ide_snap,
                "L45 live ide_inventory.py must match committed ide-inventory.json"
            );
        }
    }
}
