//! I2 测试：IDE 相关的编译器改进（IW15、IW16、IW17）。

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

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
    let p = std::env::temp_dir().join(format!("x_tester_a_iw_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- IW15: x build --json 包含 net / keys / listen 列表 ---

#[test]
fn i2_iw15_build_json_includes_net_keys_listen() {
    let dir = temp_dir("iw15");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("x.pack"),
        "pack iw15 @1.0.0\nallow net \"api.example.com\"\nallow key \"model\"\nlisten \":8080\" to Web.web\n",
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.net

/// 联网线。
strand NetCli @1 {
    need http: net.Http@1
    /// 工具。
    tool ping() -> I64 {
        return 1
    }
}

/// 监听线。
strand Web @1 {
    /// 网页处理。
    give web: net.Handler@1
    weave {
        provide web = self
    }
    fn handle(req: net.Request) -> net.Response {
        return net.Response { status: 200, headers: [], body: req.body }
    }
}

/// 普通线。
strand Plain @1 {
    /// 工具。
    tool v() -> I64 {
        return 0
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    let r = Command::new(x_bin())
        .args(["build", "--json"])
        .arg(&pkg)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build --json 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let rows: Vec<Value> = String::from_utf8_lossy(&r.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 3);

    let net_cli = rows.iter().find(|v| v["image"] == "iw15.NetCli").unwrap();
    assert_eq!(net_cli["net"], json!(["api.example.com"]));
    assert_eq!(net_cli["keys"], json!(["model"]));
    assert_eq!(net_cli["listen"], json!([]));

    let web = rows.iter().find(|v| v["image"] == "iw15.Web").unwrap();
    assert_eq!(web["net"], json!([]));
    assert_eq!(web["keys"], json!([]));
    assert_eq!(web["listen"], json!([":8080"]));

    let plain = rows.iter().find(|v| v["image"] == "iw15.Plain").unwrap();
    assert_eq!(plain["net"], json!([]));
    assert_eq!(plain["keys"], json!([]));
    assert_eq!(plain["listen"], json!([]));

    let _ = fs::remove_dir_all(&dir);
}

// --- IW16 & IW17: 推断类型分支不写 use 也能匹配、写了不报 X0162、project. 提示 use std.project ---

#[test]
fn i2_iw16_iw17_inferred_variants_and_project_hint() {
    let dir = temp_dir("iw16_17");
    let x = x_bin();

    // IW16a: 不写 use std.upgrade 也能匹配 reweave 结果的 failed/rejected 等分支
    let no_use = dir.join("no_use.x");
    fs::write(
        &no_use,
        r#"/// 接口。
pub interface W @1 {
    /// 跑。
    fn f() -> I64
}
/// 主控。
strand M @1 {
    need w: W@1 optional
    /// 换线。
    tool up(p: String) -> String uses reweave {
        const r = reweave {
            replace w with p
        }
        return match r {
            ok(_) => "ok"
            err(failed(reason)) => reason
            err(rejected) => "rej"
            err(denied) => "den"
            err(missing) => "mis"
            err(busy) => "bus"
            err(bad_image(s)) => s
            err(conflict(s)) => s
        }
    }
}
"#,
    )
    .unwrap();
    let r = Command::new(&x).arg("check").arg(&no_use).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "IW16 不写 use std.upgrade 应通过:\n{}",
        String::from_utf8_lossy(&r.stdout)
    );

    // IW16b: 写了 use std.upgrade 且只在 match 分支用到 -> 不报 X0162
    let with_use = dir.join("with_use.x");
    fs::write(
        &with_use,
        format!("use std.upgrade\n\n{}", fs::read_to_string(&no_use).unwrap()),
    )
    .unwrap();
    let r = Command::new(&x)
        .args(["check", "--json"])
        .arg(&with_use)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0));
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(
        !out.contains("X0162"),
        "IW16 写了 use std.upgrade 且匹配分支不应报 X0162:\n{out}"
    );

    // IW17: 没写 use 就用 project. -> X0170 提示 use std.project
    let hint_file = dir.join("hint.x");
    fs::write(
        &hint_file,
        "/// 线。\nstrand S @1 {\n    need app: project.Project@1\n}\n",
    )
    .unwrap();
    let r = Command::new(&x)
        .args(["check", "--json"])
        .arg(&hint_file)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(
        out.contains("X0170") && out.contains("use std.project"),
        "IW17 应报 X0170 并提示 use std.project:\n{out}"
    );

    let _ = fs::remove_dir_all(&dir);
}
