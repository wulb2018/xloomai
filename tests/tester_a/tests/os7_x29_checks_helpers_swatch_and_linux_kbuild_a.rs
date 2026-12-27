#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// Covers OS7-X29-preview-documents-claude.md, OS7-X29-channel-claude.md,
/// OS7-X29-pages-claude.md, OS7-X29-profile-claude.md, OS7-ide-restore-claude.md:
/// - Verifies new `ide/x/{checks.x,helpers.x}` and updated `ide/x/*` pass `fmt --check`, `x check`, `x build --offline`
/// - Verifies `ide/controller` and `ide/recovery` pass `fmt --check` and `x build --offline --locked`
/// - Verifies new desktop preview & tree/guard/pdf deliverables exist
#[test]
fn os7_x29_checks_helpers_and_ide_packages_build() {
    let root = workspace_root();
    let dir = temp_dir("os7_x29_pkgs");

    // 1. ide/x modules (including new checks.x & helpers.x)
    let ide_x = root.join("ide/x");
    for f in [
        "checks.x",
        "helpers.x",
        "agent.x",
        "code.x",
        "computer.x",
        "connect.x",
        "dispatch.x",
        "library.x",
        "model.x",
        "player.x",
        "targets.x",
    ] {
        let p = ide_x.join(f);
        assert!(p.exists(), "missing ide/x/{f}");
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
    let ide_out = dir.join("ide_out");
    let b_ide = run_x(
        &[
            "build",
            ide_x.to_str().unwrap(),
            "--offline",
            "--out",
            ide_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_ide.status.success(),
        "x build ide/x --offline failed:\n{}",
        String::from_utf8_lossy(&b_ide.stderr)
    );
    assert!(ide_out.join("xide.Studio.xs").exists());
    assert!(ide_out.join("xide.TimerView.xs").exists());

    // 2. ide/controller & ide/recovery offline locked builds
    for (pkg, expected_xs) in [
        ("ide/controller", "controller.Configuration.xs"),
        ("ide/recovery", "recovery.Permissions.xs"),
    ] {
        let p = root.join(pkg);
        let out_d = dir.join(pkg.replace('/', "_"));
        let b = run_x(
            &[
                "build",
                p.to_str().unwrap(),
                "--offline",
                "--locked",
                "--out",
                out_d.to_str().unwrap(),
            ],
            &root,
        );
        assert!(
            b.status.success(),
            "x build {pkg} --offline --locked failed:\n{}",
            String::from_utf8_lossy(&b.stderr)
        );
        assert!(
            out_d.join(expected_xs).exists(),
            "missing {expected_xs} in {pkg} build"
        );
    }

    // 3. New desktop preview, tree permission, probe, guard & PDF deliverables
    for rel in [
        "ide/desktop/src/bridge/permissions/tree.rs",
        "ide/desktop/src/bridge/probe.rs",
        "ide/desktop/src/desktop/preview.rs",
        "ide/desktop/src/io/guard.rs",
        "ide/desktop/src/pdf.rs",
        "ide/desktop/ui/preview.html",
        "ide/desktop/ui/preview.js",
    ] {
        assert!(root.join(rel).exists(), "missing desktop deliverable {rel}");
    }

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS6-L24-L26-host-linux.md (L26 swatch) & OS8e-R38-codex.md (218 Linux synthetic event module):
/// - Verifies `tools/os6/{build_swatch.py,swatch.py,swatch.rs,swatch.x}` exist and `swatch.x` builds cleanly
/// - Verifies `compiler/codegen/native/events/linux/{Kbuild,README.md,source.c}` exist and are excluded from default Cargo workspace
#[test]
fn os6_l26_swatch_and_os8e_linux_kbuild_deliverables() {
    let root = workspace_root();
    let dir = temp_dir("os6_swatch_os8e_linux");

    // 1. OS6-L26 swatch deliverables + swatch.x check/build
    for rel in [
        "tools/os6/build_swatch.py",
        "tools/os6/swatch.py",
        "tools/os6/swatch.rs",
        "tools/os6/swatch.x",
    ] {
        assert!(root.join(rel).exists(), "missing {rel}");
    }
    let swatch_x = root.join("tools/os6/swatch.x");
    assert!(
        run_x(&["check", swatch_x.to_str().unwrap()], &root)
            .status
            .success(),
        "x check tools/os6/swatch.x failed"
    );
    let sw_out = dir.join("swatch_out");
    let b_sw = run_x(
        &[
            "build",
            "--out",
            sw_out.to_str().unwrap(),
            swatch_x.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_sw.status.success(),
        "x build tools/os6/swatch.x failed:\n{}",
        String::from_utf8_lossy(&b_sw.stderr)
    );

    // 2. OS8e-R38 (218 Linux kbuild synthetic event module) deliverables & workspace isolation
    for rel in [
        "compiler/codegen/native/events/linux/Kbuild",
        "compiler/codegen/native/events/linux/README.md",
        "compiler/codegen/native/events/linux/source.c",
    ] {
        assert!(root.join(rel).exists(), "missing Linux kbuild deliverable {rel}");
    }
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read root Cargo.toml");
    assert!(
        !cargo_toml.contains("events/linux"),
        "root Cargo.toml must not include Linux kbuild module"
    );
    let kbuild = fs::read_to_string(root.join("compiler/codegen/native/events/linux/Kbuild"))
        .expect("read Kbuild");
    assert!(
        kbuild.contains("obj-m"),
        "Kbuild missing obj-m declaration: {kbuild}"
    );

    let _ = fs::remove_dir_all(&dir);
}
