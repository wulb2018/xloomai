//! E1 B4–B6：工具求值、模块名转写、包依赖。
mod common;

use common::e1::*;
use std::path::{Path, PathBuf};

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
fn xs_in(dir: &Path, name: &str) -> String {
    dir.join(name).to_string_lossy().into_owned()
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
fn build_to(src: &Path, out: &Path) {
    let built = x(&[
        "build",
        src.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code(&built), 0, "build {}：{}", src.display(), both(&built));
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
fn call_tool(image: &str, spec: &str, expect: &str) {
    let out = xhost(&[image, "--call", spec]);
    assert_eq!(code(&out), 0, "{}", both(&out));
    assert!(
        stdout(&out).contains(expect),
        "期望 {expect}，实际 {}",
        stdout(&out)
    );
}

#[test]
fn e1_b4_tools_compute_expected_i64() {
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")))]
    {
        return;
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    {
        let cases = [
            ("e1/b4-eval/ints.x", "ints.Eval.xs", "1.ints", "1.ints = 5"),
            ("e1/b4-eval/logic.x", "logic.Eval.xs", "1.logic", "1.logic = 1"),
            ("e1/b4-eval/flow.x", "flow.Eval.xs", "1.flow", "1.flow = 9"),
            ("e1/b4-eval/data.x", "data.Eval.xs", "1.data", "1.data = 9"),
            ("e1/b4-eval/text.x", "text.Eval.xs", "1.text", "1.text = 3"),
            ("e1/b4-eval/list.x", "list.Eval.xs", "1.list", "1.list = 4"),
            ("e1/b4-eval/opt.x", "opt.Eval.xs", "1.opt", "1.opt = 8"),
            ("e1/b4-eval/generic.x", "generic.Eval.xs", "1.generic", "1.generic = 11"),
        ];
        for (rel, image, call, expect) in cases {
            let dir = workdir("b4");
            build_to(&cases_path(rel), &dir);
            call_tool(&xs_in(&dir, image), call, expect);
            let _ = std::fs::remove_dir_all(&dir);
        }

        let dir = workdir("b4-res");
        build_to(&cases_path("e1/b4-eval/opt.x"), &dir);
        call_tool(&xs_in(&dir, "opt.Eval.xs"), "1.res", "1.res = 6");
        let _ = std::fs::remove_dir_all(&dir);

        let pack = workdir("b4-cross");
        copy_dir(&cases_path("e1/b4-eval/cross"), &pack);
        let out = pack.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let built = x_in(
            &pack,
            &["build", ".", "--out", out.to_str().unwrap()],
        );
        assert_eq!(code(&built), 0, "{}", both(&built));
        call_tool(
            &xs_in(&out, "evalpack.App.xs"),
            "1.cross",
            "1.cross = 12",
        );
        let _ = std::fs::remove_dir_all(&pack);
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
fn cases_path(rel: &str) -> PathBuf {
    cases(rel)
}

fn lower_print(src: &Path) -> String {
    let out = x(&["lower", src.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "{}", both(&out));
    stdout(&out)
}

fn assert_roundtrip(src: &Path, unit_file: &Path) {
    let printed = x(&["xir", "--print", unit_file.to_str().unwrap()]);
    assert_eq!(code(&printed), 0, "{}", both(&printed));
    let again = workdir("print");
    let second = again.join("again.xir");
    std::fs::write(&second, stdout(&printed)).unwrap();
    let printed2 = x(&["xir", "--print", second.to_str().unwrap()]);
    assert_eq!(code(&printed2), 0, "{}", both(&printed2));
    assert_eq!(stdout(&printed), stdout(&printed2), "{}", src.display());
    let _ = std::fs::remove_dir_all(&again);
}

fn check_encoded(src: &Path, module: &str) {
    let enc = encode_module(module);
    let text = lower_print(src);
    assert!(text.contains(&format!("unit \"{enc}\" library")) || !text.contains(" library"), "{text}");
    assert!(text.contains(&format!("unit \"{enc}.Box\"")), "{text}");
    assert!(text.contains(&format!("strand \"{enc}.Box\"")), "{text}");
    assert!(text.contains(&format!("\"{enc}.Point\"")), "{text}");
    assert!(text.contains(&format!("iface \"{enc}.Meter\"")), "{text}");
    assert!(text.contains(&format!("give meter \"{enc}.Meter\"")), "{text}");
    assert!(text.contains(&format!("need meter \"{enc}.Meter\"")), "{text}");
    assert!(text.contains("tool read() -> \"") && text.contains(&format!("{enc}.Point")), "{text}");
    if enc != module {
        assert!(
            !text.contains(&format!("unit \"{module}\"")),
            "未转写的单元名：{text}"
        );
        assert!(
            !text.contains(&format!("\"{module}.")),
            "未转写的模块全名：{text}"
        );
    }

    let lower_out = workdir("b5-lower");
    let lowered = x(&[
        "lower",
        src.to_str().unwrap(),
        "--out",
        lower_out.to_str().unwrap(),
    ]);
    assert_eq!(code(&lowered), 0, "{}", both(&lowered));
    let box_xir = lower_out.join(format!("{enc}.Box.xir"));
    assert!(box_xir.is_file(), "缺少 {}", box_xir.display());
    assert_roundtrip(src, &box_xir);

    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    {
        let build_out = workdir("b5-build");
        build_to(src, &build_out);
        assert!(
            build_out.join(format!("{enc}.Box.xs")).is_file(),
            "缺少 {}.Box.xs",
            enc
        );
        assert!(
            build_out.join(format!("{enc}.Reader.xs")).is_file(),
            "缺少 {}.Reader.xs",
            enc
        );
        let _ = std::fs::remove_dir_all(&build_out);
    }
    let _ = std::fs::remove_dir_all(&lower_out);
}

#[test]
fn e1_b5_digit_hyphen_unicode_and_collision() {
    check_encoded(&cases("e1/b5-encode/9digit.x"), "9digit");
    check_encoded(&cases("e1/b5-encode/a-b.x"), "a-b");

    let uni_dir = workdir("b5-uni");
    let uni = uni_dir.join("盒.x");
    std::fs::copy(cases("e1/b5-encode/a-b.x"), &uni).unwrap();
    check_encoded(&uni, "盒");
    let _ = std::fs::remove_dir_all(&uni_dir);

    let clash = workdir("b5-clash");
    std::fs::copy(cases("e1/b5-encode/a-b.x"), clash.join("a-b.x")).unwrap();
    std::fs::copy(cases("e1/b5-encode/a-b.x"), clash.join("a_2d_b.x")).unwrap();
    let lower_out = clash.join("lower");
    std::fs::create_dir_all(&lower_out).unwrap();
    let lowered = x(&[
        "lower",
        clash.join("a-b.x").to_str().unwrap(),
        clash.join("a_2d_b.x").to_str().unwrap(),
        "--out",
        lower_out.to_str().unwrap(),
    ]);
    let built_dir = clash.join("build");
    std::fs::create_dir_all(&built_dir).unwrap();
    let built = x(&[
        "build",
        clash.join("a-b.x").to_str().unwrap(),
        clash.join("a_2d_b.x").to_str().unwrap(),
        "--out",
        built_dir.to_str().unwrap(),
    ]);
    let clash_text = format!(
        "lower={} {}\nbuild={} {}",
        code(&lowered),
        both(&lowered),
        code(&built),
        both(&built)
    );
    let xir_count = std::fs::read_dir(&lower_out)
        .map(|d| d.filter(|e| e.as_ref().ok().and_then(|e| e.path().extension().map(|x| x == "xir")).unwrap_or(false)).count())
        .unwrap_or(0);
    let xs_count = std::fs::read_dir(&built_dir)
        .map(|d| d.filter(|e| e.as_ref().ok().and_then(|e| e.path().extension().map(|x| x == "xs")).unwrap_or(false)).count())
        .unwrap_or(0);
    assert!(
        code(&lowered) != 0 || code(&built) != 0,
        "a-b.x 与 a_2d_b.x 转写后同名，一起 lower/build 应失败，不能静默覆盖。lower 写出 {xir_count} 个 xir，build 写出 {xs_count} 个 xs。{clash_text}"
    );
    let _ = std::fs::remove_dir_all(&clash);
}

fn pack_copy(rel: &str, tag: &str) -> PathBuf {
    let dir = workdir(tag);
    copy_dir(&cases(rel), &dir);
    dir
}

#[test]
fn e1_b6_path_and_git_lock_flags() {
    let path_pack = pack_copy("e1/b6-path", "b6-path");
    let checked = x(&["check", path_pack.to_str().unwrap()]);
    assert_eq!(code(&checked), 0, "{}", both(&checked));
    let m2 = x(&[
        "cases",
        repo()
            .join("tests/tester_b/cases/m2/e04-depend/001-path-ok")
            .to_str()
            .unwrap(),
    ]);
    assert_eq!(code(&m2), 0, "{}", both(&m2));

    let git_src = workdir("b6-git-src");
    git_init(&git_src);
    write(
        &git_src.join("x.pack"),
        "pack widgets @1.0.0\n",
    );
    write(
        &git_src.join("lib.x"),
        "/// 答案。\npub fn answer() -> I64 {\n    return 11\n}\n",
    );
    git_commit_all(&git_src, "init");
    let url = file_url(&git_src);

    let app = workdir("b6-git-app");
    write(
        &app.join("x.pack"),
        &format!("pack app @1.0.0\ndepend widgets from git \"{url}\"\n"),
    );
    write(
        &app.join("main.x"),
        "use widgets\n\n/// 应用。\nstrand App @1 {\n    weave {\n    }\n\n    /// 读答案。\n    tool n() -> I64 {\n        return widgets.answer()\n    }\n}\n",
    );

    let before = x(&["check", app.to_str().unwrap()]);
    assert_eq!(code(&before), 1, "{}", both(&before));
    let before_text = both(&before);
    assert!(before_text.contains("X0151"), "{before_text}");
    assert!(
        before_text.contains("x build") || before_text.contains("build"),
        "应提示先 build：{before_text}"
    );

    let locked_missing = x(&[
        "build",
        app.to_str().unwrap(),
        "--locked",
        "--out",
        app.join("out-locked").to_str().unwrap(),
    ]);
    assert_ne!(code(&locked_missing), 0, "{}", both(&locked_missing));

    let conflict = x(&[
        "build",
        app.to_str().unwrap(),
        "--locked",
        "--update",
        "--out",
        app.join("out-conflict").to_str().unwrap(),
    ]);
    assert_eq!(code(&conflict), 2, "{}", both(&conflict));

    let offline_miss = x(&[
        "build",
        app.to_str().unwrap(),
        "--offline",
        "--out",
        app.join("out-off").to_str().unwrap(),
    ]);
    assert_ne!(code(&offline_miss), 0, "{}", both(&offline_miss));

    let built = x(&[
        "build",
        app.to_str().unwrap(),
        "--out",
        app.join("out").to_str().unwrap(),
    ]);
    assert_eq!(code(&built), 0, "{}", both(&built));
    assert!(app.join("x.lock").is_file(), "build 后应有 x.lock");

    let after_check = x(&["check", app.to_str().unwrap()]);
    assert_eq!(code(&after_check), 0, "{}", both(&after_check));
    let after_lower = x(&["lower", app.to_str().unwrap()]);
    assert_eq!(code(&after_lower), 0, "{}", both(&after_lower));

    let offline_ok = x(&[
        "build",
        app.to_str().unwrap(),
        "--offline",
        "--out",
        app.join("out-off2").to_str().unwrap(),
    ]);
    assert_eq!(code(&offline_ok), 0, "{}", both(&offline_ok));

    // git 包内再用 path 依赖
    let inner = workdir("b6-inner");
    git_init(&inner);
    write(&inner.join("x.pack"), "pack widgets @1.0.0\ndepend nums from path \"nums\"\n");
    write(
        &inner.join("lib.x"),
        "use nums\n/// 答案。\npub fn answer() -> I64 {\n    return nums.n()\n}\n",
    );
    write(&inner.join("nums").join("x.pack"), "pack nums @1.0.0\n");
    write(
        &inner.join("nums").join("n.x"),
        "/// 数字。\npub fn n() -> I64 {\n    return 5\n}\n",
    );
    git_commit_all(&inner, "inner");
    let inner_url = file_url(&inner);
    let app2 = workdir("b6-inner-app");
    write(
        &app2.join("x.pack"),
        &format!("pack app @1.0.0\ndepend widgets from git \"{inner_url}\"\n"),
    );
    write(
        &app2.join("main.x"),
        "use widgets\nfn n() -> I64 {\n    return widgets.answer()\n}\n",
    );
    let inner_build = x(&[
        "build",
        app2.to_str().unwrap(),
        "--out",
        app2.join("out").to_str().unwrap(),
    ]);
    assert_eq!(code(&inner_build), 0, "{}", both(&inner_build));
    let inner_check = x(&["check", app2.to_str().unwrap()]);
    assert_eq!(code(&inner_check), 0, "{}", both(&inner_check));

    // 同一依赖读入两次：两个模块 use 同一个包，诊断不重复
    write(
        &app2.join("other.x"),
        "use widgets\nfn m() -> I64 {\n    return widgets.missing()\n}\n",
    );
    write(
        &app2.join("main.x"),
        "use widgets\nfn n() -> I64 {\n    return widgets.missing()\n}\n",
    );
    let dup = x(&["check", app2.to_str().unwrap()]);
    let dup_text = both(&dup);
    let missing_count = dup_text.matches("X0170").count();
    assert!(
        missing_count <= 2,
        "同一依赖被读入两次时诊断会重复：{dup_text}"
    );

    // 版本不满足、包名不符
    let bad_ver = workdir("b6-ver");
    git_init(&bad_ver);
    write(&bad_ver.join("x.pack"), "pack widgets @1.0.0\n");
    write(
        &bad_ver.join("lib.x"),
        "pub fn answer() -> I64 {\n    return 1\n}\n",
    );
    git_commit_all(&bad_ver, "ver");
    let ver_app = workdir("b6-ver-app");
    write(
        &ver_app.join("x.pack"),
        &format!(
            "pack app @1.0.0\ndepend widgets @2 from git \"{}\"\n",
            file_url(&bad_ver)
        ),
    );
    write(&ver_app.join("main.x"), "use widgets\nfn n() {}\n");
    let ver_build = x(&["build", ver_app.to_str().unwrap(), "--out", ver_app.join("out").to_str().unwrap()]);
    assert_ne!(code(&ver_build), 0, "{}", both(&ver_build));
    assert!(both(&ver_build).contains("X0151"), "{}", both(&ver_build));

    let name_app = workdir("b6-name-app");
    write(
        &name_app.join("x.pack"),
        &format!(
            "pack app @1.0.0\ndepend other from git \"{}\"\n",
            file_url(&bad_ver)
        ),
    );
    write(&name_app.join("main.x"), "fn n() {}\n");
    let name_build = x(&[
        "build",
        name_app.to_str().unwrap(),
        "--out",
        name_app.join("out").to_str().unwrap(),
    ]);
    assert_ne!(code(&name_build), 0, "{}", both(&name_build));
    assert!(both(&name_build).contains("X0151"), "{}", both(&name_build));

    let _ = std::fs::remove_dir_all(&path_pack);
    let _ = std::fs::remove_dir_all(&git_src);
    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&inner);
    let _ = std::fs::remove_dir_all(&app2);
    let _ = std::fs::remove_dir_all(&bad_ver);
    let _ = std::fs::remove_dir_all(&ver_app);
    let _ = std::fs::remove_dir_all(&name_app);
}
