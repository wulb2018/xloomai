//! M6 B4–B6 测试：膜 XIR 校验、降级（v0.1 与 v0.2）与端到端 x build。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_m6_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn m6_b4_b5_lower_membrane_v01_and_v02() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("b5_lower");
    let src = dir.join("mem_lower.x");
    fs::write(
        &src,
        r#"/// 坐标记录。
record Pos {
    x: F32
    y: F32
}

/// 膜声明（含只读、可写记录与分层字段）。
membrane Eng @1 {
    from shared "Local\\b5_eng"
    field fps: F32 at 0 read
    field pos: Pos at 8 write
    field vol: F32 at 16 write layered
}

/// 读写膜字段的线。
strand Driver @1 {
    need e: Eng@1

    weave {
        const y_val = e.pos.y
        const doubled = e.fps + e.fps
        e.pos <~ Pos { x: doubled, y: y_val }
        e.vol <~ 0.5
    }
}
"#,
    )
    .unwrap();

    for (tag, extra) in [("v02", vec![]), ("v01", vec!["--xir", "0.1"])] {
        let out_dir = dir.join(format!("out_{tag}"));
        let mut cmd = Command::new(&x);
        cmd.arg("lower").arg(&src).arg("--out").arg(&out_dir).args(&extra);
        let out = cmd.output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "{tag} x lower 失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );

        let xir_path = out_dir.join("mem_lower.Driver.xir");
        assert!(xir_path.exists(), "{tag} 应生成 mem_lower.Driver.xir");

        // B4: 降级出来的 XIR 应能通过 x xir 校验
        let chk = Command::new(&x).arg("xir").arg(&xir_path).output().unwrap();
        assert_eq!(
            chk.status.code(),
            Some(0),
            "{tag} x xir 校验失败:\n{}",
            String::from_utf8_lossy(&chk.stderr)
        );

        let xir = fs::read_to_string(&xir_path).unwrap();

        // B5: 类型表包含 mem_lower.Pos，布局为 x@0, y@4, size 8 align 4
        assert!(
            xir.contains("type \"mem_lower.Pos\" record size 8 align 4"),
            "{tag} 类型表应含 mem_lower.Pos 布局:\n{xir}"
        );

        // B5: 线头部 write 列出 e.pos 与 e.vol，不列只读的 e.fps
        assert!(xir.contains("write e.pos"), "{tag} 应声明 write e.pos:\n{xir}");
        assert!(xir.contains("write e.vol"), "{tag} 应声明 write e.vol:\n{xir}");
        assert!(!xir.contains("write e.fps"), "{tag} 只读字段不应出现在 write 列表:\n{xir}");

        // B5: 读 e.pos.y 是一次 host.field_read e.pos，再从副本取子字段
        assert_eq!(
            xir.matches("host.field_read e.pos,").count(),
            1,
            "{tag} e.pos.y 应只生成一次 host.field_read e.pos:\n{xir}"
        );
        // B5: 同一个字段在表达式里出现两次（e.fps + e.fps）就读两次
        assert_eq!(
            xir.matches("host.field_read e.fps,").count(),
            2,
            "{tag} e.fps + e.fps 应生成两次 host.field_read e.fps:\n{xir}"
        );
        // B5: <~ 各自生成一次 host.field_write
        assert_eq!(
            xir.matches("host.field_write e.pos,").count(),
            1,
            "{tag} 应有一次 host.field_write e.pos:\n{xir}"
        );
        assert_eq!(
            xir.matches("host.field_write e.vol,").count(),
            1,
            "{tag} 应有一次 host.field_write e.vol:\n{xir}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn m6_b6_build_e2e_ok_and_errors_produce_no_image() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("b6_build");

    // 1. spec/examples/perf_tuner.x 能成功 x build
    let perf_out = dir.join("perf_out");
    let perf_src = workspace_root().join("spec").join("examples").join("perf_tuner.x");
    let out = Command::new(&x)
        .arg("build")
        .arg(&perf_src)
        .arg("--out")
        .arg(&perf_out)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "perf_tuner.x build 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(perf_out.join("perf_tuner.PerfTuner.xs").exists());

    // 2. 自写带记录字段和 layered 字段的膜程序也能成功 x build
    let custom_src = dir.join("custom_mem.x");
    fs::write(
        &custom_src,
        r#"/// 音频设置。
record AudioCfg {
    muted: Bool
    gain: F32
}

/// 音频膜。
membrane AudioMem @1 {
    from shared "Local\\b6_audio"
    field cfg: AudioCfg at 0 write
    field vol: F32 at 8 write layered
}

/// 音频控制线。
strand AudioCtrl @1 {
    need a: AudioMem@1

    weave {
        const cur = a.cfg
        a.cfg <~ AudioCfg { muted: cur.muted, gain: 0.8 }
        a.vol <~ 0.5
    }
}
"#,
    )
    .unwrap();
    let custom_out = dir.join("custom_out");
    let out = Command::new(&x)
        .arg("build")
        .arg(&custom_src)
        .arg("--out")
        .arg(&custom_out)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "custom_mem.x build 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(custom_out.join("custom_mem.AudioCtrl.xs").exists());

    // 3. 含 X0612 / X0613 / X0614 / X0453 的程序 x build 失败且不生成镜像
    let bad_cases = [
        (
            "bad_x0612.x",
            "/// m\nmembrane M @1 {\n    from shared \"Local\\\\x\"\n    field s: String at 0 read\n}\n/// s\nstrand S @1 {\n    need m: M@1\n    weave {\n        log(\"hi\")\n    }\n}\n",
        ),
        (
            "bad_x0613.x",
            "/// m\nmembrane M @1 {\n    from shared \"Local\\\\x\"\n    field n: U32 at 2 read\n}\n/// s\nstrand S @1 {\n    need m: M@1\n    weave {\n        log(\"hi\")\n    }\n}\n",
        ),
        (
            "bad_x0614.x",
            "/// m\nmembrane M @1 {\n    from shared \"Local\\\\x\"\n    field a: U32 at 0 read\n    field b: U16 at 2 read\n}\n/// s\nstrand S @1 {\n    need m: M@1\n    weave {\n        log(\"hi\")\n    }\n}\n",
        ),
        (
            "bad_x0453.x",
            "/// m\nmembrane M @1 {\n    from shared \"Local\\\\x\"\n    field a: U32 at 0 read\n}\n/// s\nstrand S @1 {\n    need m: M@1\n    weave {\n        const h = m\n        log(\"hi\")\n    }\n}\n",
        ),
    ];

    for (fname, content) in bad_cases {
        let fpath = dir.join(fname);
        let bout = dir.join(format!("out_{fname}"));
        fs::write(&fpath, content).unwrap();
        let res = Command::new(&x)
            .arg("build")
            .arg(&fpath)
            .arg("--out")
            .arg(&bout)
            .output()
            .unwrap();
        assert_ne!(res.status.code(), Some(0), "{fname} 应构建失败");
        let has_xs = Path::new(&bout)
            .read_dir()
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .any(|e| e.path().extension().and_then(|s| s.to_str()) == Some("xs"));
        assert!(!has_xs, "{fname} 构建失败不应生成 .xs 镜像");
    }

    let _ = fs::remove_dir_all(&dir);
}
