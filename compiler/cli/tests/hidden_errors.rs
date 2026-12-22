//! 选中的文件没有错误、包里别的文件或依赖的依赖有错误时，要产出代码的命令必须停下（spec/modules.md 第 6 节）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().expect("有上级目录")).expect("能建目录");
        std::fs::write(p, text).expect("能写");
    }
}

fn x(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_x")).args(args).output().expect("能运行 x");
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    (o.status.code().unwrap_or(-1), text)
}

fn fresh(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

const GOOD: &str = "/// 线。\nstrand S @1 {\n    /// 给出一。\n    tool one() -> I64 {\n        return helper()\n    }\n}\n\nfn helper() -> I64 {\n    return 1\n}\n";

#[test]
fn errors_in_sibling_files_stop_output() {
    let dir = fresh("hidden_sibling");
    write(&dir, &[("x.pack", "pack hid @0.1.0\n"), ("hid.x", GOOD), ("other.x", "fn bad() -> I64 {\n    return \"文字\"\n}\n")]);
    let file = dir.join("hid.x");
    let file = file.to_str().expect("路径是 UTF-8");
    let out = dir.join("build");
    assert_eq!(x(&["check", file]).0, 0, "只检查这个文件时照旧没有错误");
    for args in [vec!["lower", file], vec!["build", file, "--out", out.to_str().expect("路径是 UTF-8")], vec!["tools", file]] {
        let (code, text) = x(&args);
        assert_eq!(code, 1, "{args:?}\n{text}");
        assert!(text.contains("other.x:2:") && !text.contains("return 0"), "{args:?}\n{text}");
    }
    assert!(!out.exists());
}

#[test]
fn errors_in_indirect_dependencies_stop_output() {
    let dir = fresh("hidden_dep");
    write(
        &dir,
        &[
            ("a/x.pack", "pack a @0.1.0\n\ndepend b @0.1.0 from path \"../b\"\n"),
            ("a/a.x", &GOOD.replace("return 1", "return b.two()").replacen("/// 线。", "use b\n\n/// 线。", 1)),
            ("b/x.pack", "pack b @0.1.0\n\ndepend c @0.1.0 from path \"../c\"\n"),
            ("b/b.x", "use c\n\n/// 二。\npub fn two() -> I64 {\n    return c.three()\n}\n"),
            ("c/x.pack", "pack c @0.1.0\n"),
            ("c/c.x", "/// 三。\npub fn three() -> I64 {\n    return 3\n}\n\nfn bad() -> I64 {\n    return nothing\n}\n"),
        ],
    );
    let a = dir.join("a");
    let (code, text) = x(&["lower", a.to_str().expect("路径是 UTF-8")]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("c.x:7:") && !text.contains("return 0"), "{text}");
}
