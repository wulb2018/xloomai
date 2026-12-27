#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use x_files::objects::{Rights, Root};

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

/// Covers OS7-L29-mcp-context-linux.md (213), OS7-L29-mcp-drain-linux.md (207),
/// OS7-X29-pages-claude.md, OS7-X29-content-claude.md, and OS7-R29-codex.md (210):
/// - Verifies `runtime/mcp/src/process.rs` defines the 41-entry PASS allowlist + Linux 4 lowercase proxy vars
/// - Verifies `runtime/mcp/src/{reap.rs,checked.rs}` & `CHECKED.md` deliverables
/// - Verifies `x_files::objects::Root::directory` rejects UNC and device paths on Windows
/// - Verifies `ide/x/{agent.x,connect.x}` pass `fmt --check`, `x check`, and `x build --offline`
#[test]
fn os7_mcp_context_drain_r29_unc_and_ide_x() {
    let root = workspace_root();
    let dir = temp_dir("os7_mcp_r29");

    // 1. Verify MCP context allowlist (41 base entries) & reap/checked deliverables
    let proc_rs = fs::read_to_string(root.join("runtime/mcp/src/process.rs"))
        .expect("read runtime/mcp/src/process.rs");
    let start = proc_rs.find("const PASS: &[&str] = &[").expect("PASS const");
    let end = proc_rs[start..].find("];").expect("PASS end");
    let pass_block = &proc_rs[start..start + end];
    let pass_count = pass_block
        .lines()
        .filter(|l| l.trim().starts_with('"'))
        .count();
    assert_eq!(
        pass_count, 41,
        "expected 41 inherited env entries in PASS, found {pass_count}"
    );
    assert!(
        proc_rs.contains("http_proxy")
            && proc_rs.contains("https_proxy")
            && proc_rs.contains("all_proxy")
            && proc_rs.contains("no_proxy"),
        "Linux lowercase proxy entries missing in process.rs"
    );

    for rel in [
        "runtime/mcp/src/reap.rs",
        "runtime/mcp/src/checked.rs",
        "runtime/mcp/CHECKED.md",
        "runtime/core/src/consent/scoped/leaf/tree.rs",
        "runtime/core/consent.md",
        "ide/desktop/src/bridge/permissions/connector.rs",
        "ide/desktop/src/bridge/permissions/connector/local.rs",
    ] {
        assert!(root.join(rel).exists(), "missing {rel}");
    }

    // 2. R29 (cfd2f63): UNC and device paths must be rejected by Root::directory
    #[cfg(windows)]
    {
        for bad in [
            r"\\server\share",
            r"\\?\UNC\server\share",
            r"\\.\PhysicalDrive0",
        ] {
            let res = Root::directory(Path::new(bad), Rights::default());
            assert!(
                res.is_err(),
                "Root::directory must reject UNC/device path: {bad}"
            );
        }
    }

    // Also verify valid temp directory succeeds cleanly on both platforms
    let valid_root = dir.join("valid_root");
    fs::create_dir_all(&valid_root).unwrap();
    assert!(
        Root::directory(&valid_root, Rights::default()).is_ok(),
        "Root::directory should accept normal temp dir"
    );

    // 3. ide/x updated agent.x & connect.x pass fmt --check, check, build --offline
    let ide_x = root.join("ide/x");
    for f in ["agent.x", "connect.x"] {
        let p = ide_x.join(f);
        assert!(
            run_x(&["fmt", "--check", p.to_str().unwrap()], &root)
                .status
                .success(),
            "ide/x/{f} fmt --check failed"
        );
    }
    assert!(
        run_x(&["check", ide_x.to_str().unwrap()], &root)
            .status
            .success(),
        "x check ide/x failed"
    );
    let out_ide = dir.join("ide_out");
    let b = run_x(
        &[
            "build",
            ide_x.to_str().unwrap(),
            "--offline",
            "--out",
            out_ide.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b.status.success(),
        "x build ide/x --offline failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS8e-R38-codex.md & OS8-L37-L38-linux.md (KMDF candidate deliverables & isolation):
/// - Verifies KMDF files exist under `compiler/codegen/native/events/kmdf/`
/// - Verifies root `Cargo.toml` does NOT include `kmdf` (normal workspace builds never trigger WDK)
/// - Verifies `XR38.inf` declares expected KMDF service/class metadata without modifying host
#[test]
fn os8e_r38_kmdf_deliverables_and_workspace_isolation() {
    let root = workspace_root();

    for rel in [
        "compiler/codegen/native/events/kmdf/README.md",
        "compiler/codegen/native/events/kmdf/XR38.inf",
        "compiler/codegen/native/events/kmdf/build.ps1",
        "compiler/codegen/native/events/kmdf/driver.c",
    ] {
        assert!(root.join(rel).exists(), "missing KMDF deliverable {rel}");
    }

    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    assert!(
        !cargo_toml.contains("kmdf"),
        "root Cargo.toml must not include kmdf/WDK builds"
    );

    let inf = fs::read_to_string(root.join("compiler/codegen/native/events/kmdf/XR38.inf"))
        .expect("read XR38.inf");
    assert!(
        inf.contains("[Version]") && inf.contains("KmdfLibraryVersion"),
        "XR38.inf missing expected KMDF sections"
    );
}
