//! 用真的 `x lsp` 测，所以要先编译好 `x`。

use super::*;

fn x() -> PathBuf {
    let name = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Some(x) = std::env::var_os("X_BIN") {
        return x.into();
    }
    let me = std::env::current_exe().unwrap();
    me.ancestors()
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
        .expect("run cargo build -p x first")
}

/// 一个临时的项目，路径里有空格和中文。
struct Project(PathBuf);

const LIB: &str = "\
/// 一条结果。
pub record Hit {
    /// 标题😀。
    title: String
}

/// 搜索服务。
pub interface Search @1 {
    fn query(text: String) -> List[Hit]
}
";
const APP: &str = "\
use demo
use std.json

strand Ask @1 {
    need search: demo.Search@1

    /// 查标题。
    /// text: 要找的文字
    tool find(text: String) -> String {
        const title = \"猫\"
        const hit = demo.Hit { title: \"😀\\{title}\" }
        return hit.title
    }
}
";

impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("x-code 项目 {name} {}", std::process::id()));
        let p = Self(dir);
        p.write("x.pack", "pack demo @1.0.0\n");
        p.write("lib.x", LIB);
        p.write("app/main.x", APP);
        p
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn code(&self) -> Code {
        Code::start(&x(), &self.0).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn questions_are_answered() {
    let p = Project::new("问");
    let c = p.code();
    let ok = |s: &str| Ok::<String, String>(s.into());
    assert_eq!(
        c.definition("app/main.x", 11, "demo.Hit"),
        ok("lib.x:2 pub record Hit {")
    );
    assert_eq!(
        c.definition(
            "app\\main.x"
                .replace('\\', std::path::MAIN_SEPARATOR_STR)
                .as_str(),
            5,
            "Search"
        ),
        ok("lib.x:8 pub interface Search @1 {")
    );
    assert_eq!(
        c.definition("./app/../lib.x", 9, "Hit"),
        ok("lib.x:2 pub record Hit {")
    );
    let full = p.0.join("lib.x");
    assert_eq!(
        c.definition(full.to_str().unwrap(), 9, "Hit"),
        ok("lib.x:2 pub record Hit {")
    );
    assert_eq!(
        c.references("lib.x", 2, "Hit"),
        ok(
            "app/main.x:11 const hit = demo.Hit { title: \"😀\\{title}\" }\n\
            lib.x:2 pub record Hit {\n\
            lib.x:9 fn query(text: String) -> List[Hit]"
        )
    );
    let about = c.about("app/main.x", 12, "hit.title").unwrap();
    assert!(
        about.contains("title: String") && about.contains("标题😀。"),
        "{about}"
    );
    // 同一行里的 title，一个是字段，一个是局部的名字，前面还有表情符号。
    assert_eq!(
        c.definition("app/main.x", 11, "title"),
        ok("(2 different `title` on this line, in order)\n\
            lib.x:4 title: String\n\
            app/main.x:10 const title = \"猫\"")
    );
    // 行号不准，用最近的。
    assert_eq!(
        c.definition("lib.x", 5, "title"),
        ok("(no `title` on line 5; this is line 4)\nlib.x:4 title: String")
    );
    assert_eq!(
        c.outline("app/main.x"),
        ok("app/main.x:4 strand Ask @1 {\n\
            app/main.x:5     need search: demo.Search@1\n\
            app/main.x:9     tool find(text: String) -> String {")
    );
}

#[test]
fn the_disk_is_always_right() {
    let p = Project::new("改");
    let c = p.code();
    let hit = || c.definition("app/main.x", 11, "Hit");
    assert_eq!(hit().unwrap(), "lib.x:2 pub record Hit {");
    // 往下挪两行。开头有 BOM、换行是 CRLF 也一样。
    p.write(
        "lib.x",
        &format!(
            "\u{feff}{}",
            format!("// a\n// b\n{LIB}").replace('\n', "\r\n")
        ),
    );
    assert_eq!(hit().unwrap(), "lib.x:4 pub record Hit {");
    // 搬到新文件，旧文件删掉。
    p.write("more.x", LIB);
    std::fs::remove_file(p.0.join("lib.x")).unwrap();
    assert_eq!(hit().unwrap(), "more.x:2 pub record Hit {");
    assert!(c.outline("lib.x").unwrap_err().contains("file not found"));
    // 改到一半：一个文件里少了括号，别的声明照样查得到。
    let broken = LIB.replace("List[Hit]\n}", "List[Hit");
    p.write("more.x", &broken);
    assert_eq!(hit().unwrap(), "more.x:2 pub record Hit {");
    p.write(
        "app/main.x",
        &APP.replace("return hit.title", "return hit.title("),
    );
    assert_eq!(hit().unwrap(), "more.x:2 pub record Hit {");
    assert!(c
        .outline("app/main.x")
        .unwrap()
        .contains("app/main.x:4 strand Ask @1 {"));
    // 包的清单也算：没有清单，就找不到别的文件里的东西。
    p.write("more.x", LIB);
    p.write("app/main.x", APP);
    assert!(hit().is_ok());
    std::fs::remove_file(p.0.join("x.pack")).unwrap();
    assert!(hit().is_err());
}

#[test]
fn a_broken_file_on_a_fresh_start() {
    let p = Project::new("坏");
    p.write("lib.x", &LIB.replace("List[Hit]\n}", "List[Hit"));
    assert_eq!(
        p.code().definition("app/main.x", 11, "Hit").unwrap(),
        "lib.x:2 pub record Hit {"
    );
}

#[test]
fn it_starts_again_after_a_crash() {
    let p = Project::new("崩");
    let c = p.code();
    for _ in 0..3 {
        c.client.lock().unwrap().as_mut().unwrap().crash();
        assert_eq!(
            c.definition("lib.x", 9, "Hit").unwrap(),
            "lib.x:2 pub record Hit {"
        );
    }
}

#[test]
fn several_threads_can_ask() {
    let p = Project::new("多");
    let c = p.code();
    std::thread::scope(|s| {
        for n in 0..8 {
            let c = &c;
            s.spawn(move || {
                for _ in 0..20 {
                    let (name, want) = if n % 2 == 0 {
                        ("Hit", "lib.x:2")
                    } else {
                        ("query", "lib.x:9")
                    };
                    assert!(c.definition("lib.x", 9, name).unwrap().starts_with(want));
                }
            });
        }
    });
}

#[test]
fn the_standard_library_is_named() {
    let p = Project::new("标准");
    p.write("app/main.x", "use std.json\n\nfn read(text: String) -> Result[json.Json, json.JsonErr] {\n    return json.parse(text)\n}\n");
    let got = p.code().definition("app/main.x", 4, "json.parse").unwrap();
    assert!(
        got.starts_with("standard library std.json:") && got.contains("fn parse("),
        "{got}"
    );
}

/// 依赖的包在项目目录外面，给完整的路径。它改过也算数。
#[test]
fn a_dependency_is_found() {
    let p = Project::new("依赖");
    p.write("other/x.pack", "pack other @1.0.0\n");
    p.write("other/lib.x", LIB);
    p.write(
        "mine/x.pack",
        "pack mine @1.0.0\n\ndepend other @1.0 from path \"../other\"\n",
    );
    p.write(
        "mine/a.x",
        "use other\n\nfn first(all: List[other.Hit]) -> I64 {\n    return all.len()\n}\n",
    );
    let c = Code::start(&x(), &p.0.join("mine")).unwrap();
    let hit = || c.definition("a.x", 3, "other.Hit").unwrap();
    let place = p.0.join("other/lib.x").to_string_lossy().replace('\\', "/");
    assert_eq!(hit(), format!("{place}:2 pub record Hit {{"));
    p.write("other/lib.x", &format!("// a\n{LIB}"));
    assert_eq!(hit(), format!("{place}:3 pub record Hit {{"));
}

#[test]
fn implementations_are_listed() {
    let p = Project::new("实现");
    p.write("web/web.x", "use demo\n\n/// 上网搜。\nstrand Web @1 {\n    /// 搜索。\n    give search: demo.Search@1\n\n    weave {\n        provide search = self\n    }\n\n    fn query(text: String) -> List[demo.Hit] {\n        return [demo.Hit { title: text }]\n    }\n}\n");
    let c = p.code();
    let ok = |s: &str| Ok::<String, String>(s.into());
    let strand = ok("web/web.x:4 strand Web @1 {");
    assert_eq!(c.implementations("lib.x", 8, "Search"), strand);
    assert_eq!(c.implementations("app/main.x", 5, "search"), strand);
    assert_eq!(
        c.implementations("lib.x", 9, "query"),
        ok("web/web.x:12 fn query(text: String) -> List[demo.Hit] {")
    );
    for (file, line, name) in [("lib.x", 2, "Hit"), ("app/main.x", 9, "find")] {
        let e = c.implementations(file, line, name).unwrap_err();
        assert!(e.contains("no strand provides"), "{e}");
    }
}

#[test]
fn mistakes_are_explained() {
    let p = Project::new("错");
    p.write("empty.x", "// 只有注释里的 Hit\n");
    let c = p.code();
    for (got, part) in [
        (c.definition("nope.x", 1, "a"), "file not found"),
        (
            c.definition("../a.x", 1, "a"),
            "is not in the project folder",
        ),
        (
            c.definition("app/../../a.x", 1, "a"),
            "is not in the project folder",
        ),
        (
            c.definition(if cfg!(windows) { r"C:\a.x" } else { "/a.x" }, 1, "a"),
            "is not in the project folder",
        ),
        (c.definition("x.pack", 1, "demo"), "only .x files"),
        (c.definition("lib.x", 1, "Nope"), "no name `Nope`"),
        (c.definition("lib.x", 1, " "), "missing the name"),
        (c.definition("lib.x", 4, "String"), "have no definition"),
        (c.definition("empty.x", 1, "Hit"), "have no definition"),
        (c.references("empty.x", 1, "Hit"), "cannot be looked up"),
        (c.about("empty.x", 1, "Hit"), "nothing known about `Hit`"),
        (c.outline("empty.x"), "no declarations"),
        (
            Code::start(&p.0.join("no-x"), &p.0).map(|_| String::new()),
            "X compiler not found",
        ),
        (
            Code::start(&x(), &p.0.join("no")).map(|_| String::new()),
            "project folder not found",
        ),
    ] {
        let e = got.unwrap_err();
        assert!(e.contains(part), "{part}\n{e}");
    }
}

/// 项目目录怎么写都行：`canonicalize` 给的写法，盘符小写。
#[test]
fn the_folder_can_be_written_in_other_ways() {
    let p = Project::new("写法");
    let text = p.0.to_str().unwrap();
    let mut all = vec![p.0.canonicalize().unwrap()];
    if cfg!(windows) {
        all.push(PathBuf::from(text[..1].to_lowercase() + &text[1..]));
        all.push(PathBuf::from(text.replace('\\', "/") + "/"));
    }
    for folder in all {
        let c = Code::start(&x(), &folder).unwrap();
        let got = c.references("lib.x", 9, "Hit").unwrap();
        assert!(
            got.starts_with("app/main.x:11 ") && got.contains("\nlib.x:2 "),
            "{}\n{got}",
            folder.display()
        );
    }
}

#[test]
#[cfg(windows)]
fn the_case_of_a_file_name_does_not_matter() {
    let p = Project::new("大小写");
    let c = p.code();
    assert_eq!(
        c.definition("App/Main.x", 11, "Hit").unwrap(),
        "lib.x:2 pub record Hit {"
    );
    assert_eq!(
        c.outline("Lib.x").unwrap().lines().next(),
        Some("lib.x:2 pub record Hit {")
    );
}

#[test]
fn names_are_found_in_a_line() {
    let text = "let a = b\nlet 猫😀 = a.b(aa, a)\n\n// a\n";
    assert_eq!(find(text, 1, "a"), Some((0, vec![4])));
    assert_eq!(find(text, 2, "a"), Some((1, vec![10, 18])));
    assert_eq!(find(text, 2, "a.b"), Some((1, vec![12])));
    assert_eq!(find(text, 3, "a"), Some((1, vec![10, 18])));
    assert_eq!(find(text, 99, "a"), Some((3, vec![3])));
    assert_eq!(find(text, 0, "a"), Some((0, vec![4])));
    assert_eq!(find(text, 1, "c"), None);
}
