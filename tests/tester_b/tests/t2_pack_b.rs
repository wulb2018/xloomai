//! T2 P4–P6：本地 Git 依赖、锁与离线、build 后宿主运行。
mod common;

use common::e1::*;
use std::path::{Path, PathBuf};

fn widgets_repo(tag: &str, answer: i64) -> PathBuf {
    let dir = workdir(tag);
    git_init(&dir);
    write(&dir.join("x.pack"), "pack widgets @1.0.0\n");
    write(
        &dir.join("lib.x"),
        &format!("/// 答案。\npub fn answer() -> I64 {{\n    return {answer}\n}}\n"),
    );
    git_commit_all(&dir, "v1");
    dir
}

fn app_with(tag: &str, depend: &str) -> PathBuf {
    let dir = workdir(tag);
    write(
        &dir.join("x.pack"),
        &format!("pack app @1.0.0\n{depend}\n"),
    );
    write(
        &dir.join("main.x"),
        "use widgets\n\n/// 应用。\nstrand App @1 {\n    weave {\n    }\n\n    /// 读答案。\n    tool n() -> I64 {\n        return widgets.answer()\n    }\n}\n",
    );
    dir
}

fn lock_commit(app: &Path) -> String {
    let text = std::fs::read_to_string(app.join("x.lock")).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("widgets\t"))
        .unwrap_or_else(|| panic!("锁里没有 widgets：{text}"));
    line.split('\t').nth(7).unwrap_or("").to_string()
}

fn build_app(app: &Path, extra: &[&str]) -> std::process::Output {
    let out = app.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut args = vec!["build", app.to_str().unwrap(), "--out", out.to_str().unwrap()];
    args.extend_from_slice(extra);
    x(&args)
}

#[test]
fn t2_p4_git_selectors_and_committed_files_only() {
    let repo_dir = widgets_repo("p4-src", 1);
    let first = git_ok(&repo_dir, &["rev-parse", "HEAD"]).trim().to_string();
    git_ok(&repo_dir, &["tag", "v1"]);
    git_ok(&repo_dir, &["branch", "stable"]);

    write(
        &repo_dir.join("lib.x"),
        "/// 答案。\npub fn answer() -> I64 {\n    return 2\n}\n",
    );
    let second = git_commit_all(&repo_dir, "v2");
    git_ok(&repo_dir, &["tag", "release"]);
    git_ok(&repo_dir, &["branch", "release"]);
    write(
        &repo_dir.join("lib.x"),
        "/// 答案。\npub fn answer() -> I64 {\n    return 3\n}\n",
    );
    let third = git_commit_all(&repo_dir, "v3");
    git_ok(&repo_dir, &["branch", "-f", "release", &third]);

    let url = file_url(&repo_dir);

    let default_app = app_with("p4-default", &format!("depend widgets from git \"{url}\""));
    let built = build_app(&default_app, &[]);
    assert_eq!(code(&built), 0, "{}", both(&built));
    assert_eq!(lock_commit(&default_app), third, "默认应取当前 HEAD");

    let branch_app = app_with(
        "p4-branch",
        &format!("depend widgets from git \"{url}\" branch \"stable\""),
    );
    assert_eq!(code(&build_app(&branch_app, &[])), 0);
    assert_eq!(lock_commit(&branch_app), first);

    let tag_app = app_with(
        "p4-tag",
        &format!("depend widgets from git \"{url}\" tag \"v1\""),
    );
    assert_eq!(code(&build_app(&tag_app, &[])), 0);
    assert_eq!(lock_commit(&tag_app), first);

    let rev_app = app_with(
        "p4-rev",
        &format!("depend widgets from git \"{url}\" rev \"{second}\""),
    );
    assert_eq!(code(&build_app(&rev_app, &[])), 0);
    assert_eq!(lock_commit(&rev_app), second);

    let short = &second[..8];
    let short_app = app_with(
        "p4-short",
        &format!("depend widgets from git \"{url}\" rev \"{short}\""),
    );
    assert_eq!(code(&build_app(&short_app, &[])), 0);
    assert_eq!(lock_commit(&short_app), second);

    let tag_release = app_with(
        "p4-tag-release",
        &format!("depend widgets from git \"{url}\" tag \"release\""),
    );
    assert_eq!(code(&build_app(&tag_release, &[])), 0);
    assert_eq!(
        lock_commit(&tag_release),
        second,
        "同名标签应指向打标签时的提交，不是后来移动的分支"
    );

    let branch_release = app_with(
        "p4-branch-release",
        &format!("depend widgets from git \"{url}\" branch \"release\""),
    );
    assert_eq!(code(&build_app(&branch_release, &[])), 0);
    assert_eq!(lock_commit(&branch_release), third);

    let bad = app_with(
        "p4-bad",
        &format!("depend widgets from git \"{url}\" tag \"no-such-tag\""),
    );
    let bad_build = build_app(&bad, &[]);
    assert_ne!(code(&bad_build), 0, "{}", both(&bad_build));

    write(
        &repo_dir.join("lib.x"),
        "/// 答案。\npub fn answer() -> I64 {\n    return 99\n}\n",
    );
    write(&repo_dir.join("secret.x"), "pub fn leak() -> I64 {\n    return 1\n}\n");
    let dirty_app = app_with("p4-dirty", &format!("depend widgets from git \"{url}\""));
    let dirty_build = build_app(&dirty_app, &[]);
    assert_eq!(code(&dirty_build), 0, "{}", both(&dirty_build));
    let lower = x(&["lower", dirty_app.to_str().unwrap()]);
    assert_eq!(code(&lower), 0, "{}", both(&lower));
    let text = stdout(&lower);
    assert!(
        !text.contains("iconst.i64 99"),
        "不应读到源仓库未提交的修改：{text}"
    );
    assert!(
        text.contains("iconst.i64 3") || text.contains("i64 3"),
        "应使用已提交的 HEAD 值 3：{text}"
    );

    let _ = std::fs::remove_dir_all(&repo_dir);
    let _ = std::fs::remove_dir_all(&default_app);
    let _ = std::fs::remove_dir_all(&branch_app);
    let _ = std::fs::remove_dir_all(&tag_app);
    let _ = std::fs::remove_dir_all(&rev_app);
    let _ = std::fs::remove_dir_all(&short_app);
    let _ = std::fs::remove_dir_all(&tag_release);
    let _ = std::fs::remove_dir_all(&branch_release);
    let _ = std::fs::remove_dir_all(&bad);
    let _ = std::fs::remove_dir_all(&dirty_app);
}

#[test]
fn t2_p5_lock_update_offline_and_conflicts() {
    let repo_dir = widgets_repo("p5-src", 1);
    let first = git_ok(&repo_dir, &["rev-parse", "HEAD"]).trim().to_string();
    let url = file_url(&repo_dir);
    let app = app_with("p5-app", &format!("depend widgets from git \"{url}\""));

    let locked_missing = build_app(&app, &["--locked"]);
    assert_ne!(code(&locked_missing), 0, "{}", both(&locked_missing));

    assert_eq!(code(&build_app(&app, &[])), 0);
    assert_eq!(lock_commit(&app), first);

    write(
        &repo_dir.join("lib.x"),
        "/// 答案。\npub fn answer() -> I64 {\n    return 8\n}\n",
    );
    let moved = git_commit_all(&repo_dir, "moved");

    assert_eq!(code(&build_app(&app, &[])), 0);
    assert_eq!(
        lock_commit(&app),
        first,
        "分支移动后默认仍用旧提交"
    );

    assert_eq!(code(&build_app(&app, &["--update"])), 0);
    assert_eq!(lock_commit(&app), moved, "--update 才前移");

    write(
        &app.join("x.pack"),
        &format!("pack app @1.0.0\ndepend widgets @1 from git \"{url}\"\n"),
    );
    let locked_changed = build_app(&app, &["--locked"]);
    assert_ne!(
        code(&locked_changed),
        0,
        "清单变更后 --locked 应失败：{}",
        both(&locked_changed)
    );

    write(
        &app.join("x.pack"),
        &format!("pack app @1.0.0\ndepend widgets from git \"{url}\"\n"),
    );
    assert_eq!(code(&build_app(&app, &["--update"])), 0);

    let cache = app.join(".x");
    let moved_cache = workdir("p5-cache-backup");
    if cache.is_dir() {
        copy_dir(&cache, &moved_cache.join(".x"));
        std::fs::remove_dir_all(&cache).unwrap();
    }
    let offline_miss = build_app(&app, &["--offline"]);
    assert_ne!(
        code(&offline_miss),
        0,
        "缓存缺失时 --offline 应失败：{}",
        both(&offline_miss)
    );

    if moved_cache.join(".x").is_dir() {
        copy_dir(&moved_cache.join(".x"), &cache);
    }
    let hidden = workdir("p5-src-hidden");
    std::fs::rename(&repo_dir, hidden.join("repo")).unwrap();
    let offline_ok = build_app(&app, &["--offline"]);
    assert_eq!(
        code(&offline_ok),
        0,
        "源离线但缓存齐全时应成功：{}",
        both(&offline_ok)
    );
    std::fs::rename(hidden.join("repo"), &repo_dir).unwrap();

    let conflict_locked = build_app(&app, &["--locked", "--update"]);
    assert_eq!(code(&conflict_locked), 2, "{}", both(&conflict_locked));
    let conflict_offline = build_app(&app, &["--offline", "--update"]);
    assert_eq!(code(&conflict_offline), 2, "{}", both(&conflict_offline));

    let _ = std::fs::remove_dir_all(&repo_dir);
    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&moved_cache);
    let _ = std::fs::remove_dir_all(&hidden);
}

#[test]
fn t2_p6_build_lock_rebuild_host_and_git_path_rules() {
    let repo_dir = workdir("p6-src");
    git_init(&repo_dir);
    write(
        &repo_dir.join("x.pack"),
        "pack widgets @1.0.0\ndepend nums from path \"nums\"\n",
    );
    write(
        &repo_dir.join("lib.x"),
        "use nums\n/// 答案。\npub fn answer() -> I64 {\n    return nums.n()\n}\n",
    );
    write(&repo_dir.join("nums").join("x.pack"), "pack nums @1.0.0\n");
    write(
        &repo_dir.join("nums").join("n.x"),
        "/// 数字。\npub fn n() -> I64 {\n    return 4\n}\n",
    );
    git_commit_all(&repo_dir, "p6");
    let url = file_url(&repo_dir);
    let app = app_with("p6-app", &format!("depend widgets from git \"{url}\""));

    let first = build_app(&app, &[]);
    assert_eq!(code(&first), 0, "{}", both(&first));
    assert!(app.join("x.lock").is_file());
    #[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
    {
        let image = app.join("out").join("app.App.xs");
        assert!(image.is_file(), "缺少 {}", image.display());
        let host = xhost(&[image.to_str().unwrap(), "--call", "1.n"]);
        assert_eq!(code(&host), 0, "{}", both(&host));
        assert!(stdout(&host).contains("1.n = 4"), "{}", stdout(&host));
    }

    let rebuild = build_app(&app, &["--locked", "--offline"]);
    assert_eq!(code(&rebuild), 0, "{}", both(&rebuild));

    let check = x(&["check", app.to_str().unwrap()]);
    assert_eq!(code(&check), 0, "{}", both(&check));
    let lower = x(&["lower", app.to_str().unwrap()]);
    assert_eq!(code(&lower), 0, "{}", both(&lower));
    assert!(
        !both(&check).contains("下载") && !both(&lower).contains("Updating"),
        "check/lower 应只读缓存"
    );

    let escape = workdir("p6-escape");
    git_init(&escape);
    write(
        &escape.join("x.pack"),
        "pack widgets @1.0.0\ndepend nums from path \"../outside\"\n",
    );
    write(
        &escape.join("lib.x"),
        "pub fn answer() -> I64 {\n    return 1\n}\n",
    );
    git_commit_all(&escape, "escape");
    let escape_app = app_with(
        "p6-escape-app",
        &format!("depend widgets from git \"{}\"", file_url(&escape)),
    );
    let escape_build = build_app(&escape_app, &[]);
    assert_ne!(
        code(&escape_build),
        0,
        "Git 包路径依赖越界应拒绝：{}",
        both(&escape_build)
    );

    let nopack = workdir("p6-nopack");
    git_init(&nopack);
    write(
        &nopack.join("lib.x"),
        "pub fn answer() -> I64 {\n    return 1\n}\n",
    );
    git_commit_all(&nopack, "nopack");
    let nopack_app = app_with(
        "p6-nopack-app",
        &format!("depend widgets from git \"{}\"", file_url(&nopack)),
    );
    let nopack_build = build_app(&nopack_app, &[]);
    assert_ne!(
        code(&nopack_build),
        0,
        "缺 x.pack 应失败：{}",
        both(&nopack_build)
    );

    let _ = std::fs::remove_dir_all(&repo_dir);
    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&escape);
    let _ = std::fs::remove_dir_all(&escape_app);
    let _ = std::fs::remove_dir_all(&nopack);
    let _ = std::fs::remove_dir_all(&nopack_app);
}
