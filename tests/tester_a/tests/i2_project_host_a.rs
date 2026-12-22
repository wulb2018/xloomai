//! I2 测试：应用改自己的项目，宿主部分（HP1–HP21）。
#![cfg(target_arch = "x86_64")]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Project, Runtime, State};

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

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_hp_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
        .output()
        .expect("run x build");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

fn unwrap_val(r: Response<'_>) -> Value {
    match r {
        Response::Value(v) => v,
        Response::Draft(_) => panic!("unexpected Draft"),
    }
}

fn build_proxy_strand(dir: &Path) -> PathBuf {
    let pkg = dir.join("proxy_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack hpproxy @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.project

/// 把 Project 六个成员开放成工具以便测试。
strand Proxy @1 {
    need app: project.Project@1

    /// 列出文件。
    tool do_list() -> Result[List[project.Entry], project.ProjectErr] {
        return app.list()
    }

    /// 读文件。
    tool do_read(path: String) -> Result[project.Source, project.ProjectErr] {
        return app.read(path: path)
    }

    /// 写文件。
    tool do_write(changes: List[project.Change]) -> Result[Unit, project.ProjectErr] uses fire {
        const r = fire app.write(changes: changes)
            compensate none
        return r
    }

    /// 检查项目。
    tool do_check() -> Result[List[project.Problem], project.ProjectErr] {
        return app.check()
    }

    /// 测试项目。
    tool do_test() -> Result[project.Tested, project.ProjectErr] {
        return app.run_tests()
    }

    /// 编译项目。
    tool do_build() -> Result[project.Built, project.ProjectErr] {
        return app.build()
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("proxy_out");
    build_x(&pkg, &out);
    out.join("hpproxy.Proxy.xs")
}

// --- HP1, HP2, HP4, HP6, HP7, HP8, HP9, HP10, HP12, HP13, HP14, HP15 ---

#[test]
fn i2_hp1_to_hp15_project_host_files_check_test_build_and_security() {
    let dir = temp_dir("core");
    let proxy_xs = build_proxy_strand(&dir);

    // 创建一个临时被测项目
    let proj = dir.join("my_proj");
    fs::create_dir_all(&proj).unwrap();
    fs::write(proj.join("x.pack"), "pack myproj @1.0.0\n").unwrap();
    fs::write(
        proj.join("main.x"),
        "/// 演示线。\r\nstrand Demo @1 {\r\n    /// 工具。\r\n    tool val() -> I64 {\r\n        return 10\r\n    }\r\n}\r\n",
    )
    .unwrap();
    fs::write(
        proj.join("main_test.x"),
        "test \"demo val\" {\n    const d = weave Demo\n    expect d.val() == 10\n}\n",
    )
    .unwrap();
    // 不应被 list 列出的杂项
    fs::write(proj.join("x.lock"), "# lock\n").unwrap();
    fs::create_dir_all(proj.join(".hidden")).unwrap();
    fs::write(proj.join(".hidden").join("secret.x"), "fn h() {}\n").unwrap();
    // 非 UTF-8 文件（GBK 字节）
    fs::write(proj.join("gbk.x"), &[0xD6u8, 0xD0, 0xCE, 0xC4]).unwrap();

    // HP1: 未放行时必需依赖的线停在 Inactive
    {
        let rt = Runtime::new().unwrap();
        let id = rt.weave(&proxy_xs).unwrap();
        assert_eq!(rt.state(id), Some(State::Inactive));
        rt.unweave_all();
    }

    // HP4: 镜像目录包含项目目录、目录不存在、虚拟时钟、重复放行 -> 拒绝
    {
        let mut rt = Runtime::new().unwrap();
        assert!(
            rt.allow_project(
                "hpproxy.Proxy",
                "app",
                Project::new(&proj).images(&dir).tool(&bin_path("x"))
            )
            .is_err(),
            "镜像目录包含项目目录应拒绝"
        );
        assert!(
            rt.allow_project(
                "hpproxy.Proxy",
                "app",
                Project::new(&dir.join("no_such_dir")).tool(&bin_path("x"))
            )
            .is_err(),
            "不存在的目录应拒绝"
        );
        rt.allow_project("hpproxy.Proxy", "app", Project::new(&proj).tool(&bin_path("x")))
            .unwrap();
        assert!(
            rt.allow_project("hpproxy.Proxy", "app", Project::new(&proj).tool(&bin_path("x")))
                .is_err(),
            "同一个键放行两次应拒绝"
        );
    }
    {
        let mut vrt = Runtime::for_test().unwrap();
        assert!(
            vrt.allow_project("hpproxy.Proxy", "app", Project::new(&proj).tool(&bin_path("x")))
                .is_err(),
            "虚拟时钟宿主应拒绝 allow_project"
        );
    }

    // HP2: 正常放行后激活
    let mut rt = Runtime::new().unwrap();
    rt.allow_project(
        "hpproxy.Proxy",
        "app",
        Project::new(&proj)
            .tool(&bin_path("x"))
            .limits(Duration::from_secs(30), Duration::from_secs(60)),
    )
    .unwrap();
    let id = rt.weave(&proxy_xs).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    let tools = Tools::bind(&rt, id).unwrap();

    // HP6: list 按路径排序，不含 x.lock / .hidden / build
    let list_res = unwrap_val(tools.call("do_list", "{}", None).unwrap());
    let entries = list_res["ok"].as_array().expect("list ok array");
    let paths: Vec<&str> = entries
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, vec!["gbk.x", "main.x", "main_test.x", "x.pack"]);
    let _ = fs::remove_file(proj.join("x.lock"));

    // HP7: 各种坏路径 -> bad_path
    for bad in ["", "/etc/passwd", "../out.x", "a\\b.x", "foo.exe", "sub/"] {
        let r = unwrap_val(
            tools
                .call("do_read", &json!({"path": bad}).to_string(), None)
                .unwrap(),
        );
        assert!(
            r["err"]["bad_path"].is_object(),
            "坏路径 {bad:?} 应返回 bad_path，实际 {r}"
        );
    }

    // HP8: 读 CRLF -> LF；GBK -> not_text；不存在 -> missing；>1MiB -> too_large
    let main_src = unwrap_val(tools.call("do_read", r#"{"path":"main.x"}"#, None).unwrap());
    let text = main_src["ok"]["text"].as_str().unwrap();
    let rev = main_src["ok"]["rev"].as_str().unwrap().to_string();
    assert!(!text.contains("\r\n"), "CRLF 应读成 LF");
    assert!(text.contains("return 10"));

    let gbk_res = unwrap_val(tools.call("do_read", r#"{"path":"gbk.x"}"#, None).unwrap());
    assert!(gbk_res["err"]["not_text"].is_object(), "GBK 应报 not_text: {gbk_res}");

    let miss_res = unwrap_val(tools.call("do_read", r#"{"path":"nope.x"}"#, None).unwrap());
    assert!(miss_res["err"]["missing"].is_object(), "缺失应报 missing: {miss_res}");

    fs::write(proj.join("big.x"), "a".repeat(1024 * 1024 + 1)).unwrap();
    let big_res = unwrap_val(tools.call("do_read", r#"{"path":"big.x"}"#, None).unwrap());
    assert!(big_res["err"]["too_large"].is_object(), ">1MiB 应报 too_large: {big_res}");
    let _ = fs::remove_file(proj.join("big.x"));
    let _ = fs::remove_file(proj.join("gbk.x"));

    // HP10: 原子性拒绝——stale base 时同批次的新建文件也不会落盘
    let stale_res = unwrap_val(
        tools
            .call(
                "do_write",
                &json!({
                    "changes": [
                        {"path": "sub/new_file.x", "text": "fn n() -> I64 {\n    return 1\n}\n", "base": null},
                        {"path": "main.x", "text": "broken", "base": "wrong_rev"}
                    ]
                })
                .to_string(),
                None,
            )
            .unwrap(),
    );
    assert!(stale_res["err"]["stale"].is_object(), "base 不对应用 stale: {stale_res}");
    assert!(!proj.join("sub").join("new_file.x").exists(), "原子写失败不得留下任何新文件");

    // HP9: 一次建 + 改，原有 CRLF 保持，新文件用 LF
    let new_main = text.replace("return 10", "return 20");
    let ok_w = unwrap_val(
        tools
            .call(
                "do_write",
                &json!({
                    "changes": [
                        {"path": "main.x", "text": new_main, "base": rev},
                        {"path": "sub/helper.x", "text": "/// 辅助。\npub fn h() -> I64 {\n    return 1\n}\n", "base": null}
                    ]
                })
                .to_string(),
                None,
            )
            .unwrap(),
    );
    assert!(ok_w.get("ok").is_some(), "写文件应成功: {ok_w}");
    assert!(
        fs::read_to_string(proj.join("main.x")).unwrap().contains("\r\n"),
        "原来是 CRLF 的文件写回后应保持 CRLF"
    );
    assert!(
        !fs::read_to_string(proj.join("sub").join("helper.x"))
            .unwrap()
            .contains("\r\n"),
        "新建文件应使用 LF"
    );

    // HP12: check 正常为空列表
    let chk = unwrap_val(tools.call("do_check", "{}", None).unwrap());
    assert_eq!(chk["ok"].as_array().unwrap().len(), 0);

    // HP13: test（我们把 return 10 改成了 20，所以 expect == 10 应报告 1 个失败）
    let tst = unwrap_val(tools.call("do_test", "{}", None).unwrap());
    assert_eq!(tst["ok"]["passed"], json!(0));
    assert_eq!(tst["ok"]["failures"].as_array().unwrap().len(), 1);

    // HP14: build 每次生成新子目录的镜像
    let b1 = unwrap_val(tools.call("do_build", "{}", None).unwrap());
    let imgs1 = b1["ok"]["images"]
        .as_array()
        .unwrap_or_else(|| panic!("do_build 应返回 ok.images，实际: {b1}"));
    assert_eq!(imgs1.len(), 1);
    let p1 = imgs1[0]["path"].as_str().unwrap().to_string();
    assert!(proj.join("build").join(&p1).exists());

    let b2 = unwrap_val(tools.call("do_build", "{}", None).unwrap());
    let p2 = b2["ok"]["images"][0]["path"].as_str().unwrap().to_string();
    assert_ne!(p1, p2, "两次编译应放到不同的编号子目录");

    // HP15: 本地依赖指向项目目录外面 -> denied，不启动 x
    fs::write(
        proj.join("x.pack"),
        "pack myproj @1.0.0\ndepend ext @1.0.0 from path \"../outside\"\n",
    )
    .unwrap();
    let denied_chk = unwrap_val(tools.call("do_check", "{}", None).unwrap());
    assert!(
        denied_chk["err"]["denied"].is_object(),
        "指向项目外的本地依赖应报 denied: {denied_chk}"
    );

    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- HP21: 复制出来的 self_update 端到端自改自换 ---

#[test]
fn i2_hp21_self_update_end_to_end() {
    let dir = temp_dir("hp21");
    let proj = dir.join("self_update");
    fs::create_dir_all(&proj).unwrap();

    // 复制 spec/examples/self_update 到临时目录
    let src_dir = workspace_root()
        .join("spec")
        .join("examples")
        .join("self_update");
    for ent in fs::read_dir(&src_dir).unwrap().flatten() {
        let p = ent.path();
        if p.is_file() {
            fs::copy(&p, proj.join(p.file_name().unwrap())).unwrap();
        }
    }

    let init_out = dir.join("init_build");
    build_x(&proj, &init_out);
    let build_dir = proj.join("build");
    fs::create_dir_all(&build_dir).unwrap();

    let mut rt = Runtime::new().unwrap();
    rt.allow_project(
        "self_update.Main",
        "app",
        Project::new(&proj).images(&build_dir).tool(&bin_path("x")),
    )
    .unwrap();
    rt.allow_manage("self_update.Main", "work", &build_dir)
        .unwrap();

    let wid = rt.weave(&init_out.join("self_update.Worker.xs")).unwrap();
    let mid = rt.weave(&init_out.join("self_update.Main.xs")).unwrap();
    assert_eq!(rt.state(wid), Some(State::Active));
    assert_eq!(rt.state(mid), Some(State::Active));

    let mtools = Tools::bind(&rt, mid).unwrap();

    // 1. 改坏源码 -> 测试不通过并自动改回原文
    let orig_main = fs::read_to_string(proj.join("main.x")).unwrap();
    let bad_main = orig_main.replace("return \"收到：\\{text}\"", "return 123");
    let bad_res = unwrap_val(
        mtools
            .call(
                "update",
                &json!({"path": "main.x", "text": bad_main}).to_string(),
                None,
            )
            .unwrap(),
    );
    assert!(
        bad_res["ok"]
            .as_str()
            .is_some_and(|s| s.contains("没有通过，已经改回去")),
        "改坏源码应退回: {bad_res}"
    );
    assert_eq!(
        fs::read_to_string(proj.join("main.x")).unwrap().replace("\r\n", "\n"),
        orig_main.replace("\r\n", "\n"),
        "改坏后磁盘上的 main.x 应恢复原样"
    );

    // 2. 合法修改（加注释，保持测试通过）-> 编译并成功换上新版本
    let good_main = format!("// updated\n{orig_main}");
    let good_res = unwrap_val(
        mtools
            .call(
                "update",
                &json!({"path": "main.x", "text": good_main}).to_string(),
                None,
            )
            .unwrap(),
    );
    assert_eq!(good_res, json!({"ok": "换好了"}), "合法修改应编译并换上: {good_res}");

    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}
