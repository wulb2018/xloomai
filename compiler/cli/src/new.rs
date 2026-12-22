//! `x new`：建一个能检查、测试、运行的新项目（spec/run.md 第 1 节）。

use std::path::Path;
use std::process::ExitCode;

const CODE: &str = r#"/// 问候。
strand STRAND @1 {
    keep count: I64 = 0

    /// 向一个人问好。
    /// name: 对方的名字
    tool greet(name: String len 1..=20) -> String {
        set count = count + 1
        return "你好，\{name}！这是第 \{count} 次问候。"
    }
}
"#;

const TEST: &str = r#"test "记得问候过几次" {
    const h = weave STRAND
    expect h.greet("小明") == "你好，小明！这是第 1 次问候。"
    expect h.greet("小红") == "你好，小红！这是第 2 次问候。"
}
"#;

pub fn run(path: &str) -> ExitCode {
    let dir = Path::new(path);
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match make(dir, name) {
        Ok(()) => {
            let at = crate::display(dir);
            println!("建好了 {at}。接下来：\n  x test {at}\n  x run {at} greet name=小明\n  x run {at}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(2)
        }
    }
}

fn make(dir: &Path, name: &str) -> Result<(), String> {
    let plain = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
    if !plain {
        return Err(format!("`{name}` 不能当包名：要用小写字母开头，后面是小写字母、数字、下划线，例如 my_app"));
    }
    if x_syntax::token::Kw::from_str(name).is_some() {
        return Err(format!("`{name}` 是关键字，不能当包名，换一个"));
    }
    let wrong = |e: std::io::Error| format!("{}: 写不进去：{e}", crate::display(dir));
    std::fs::create_dir_all(dir).map_err(wrong)?;
    if std::fs::read_dir(dir).map_err(wrong)?.next().is_some() {
        return Err(format!("{} 里已经有东西了，换一个名字，或者先清空它", crate::display(dir)));
    }
    let strand = strand_name(name);
    let files = [
        ("x.pack".to_string(), format!("pack {name} @0.1.0\n")),
        (format!("{name}.x"), CODE.replace("STRAND", &strand)),
        (format!("{name}_test.x"), TEST.replace("STRAND", &strand)),
    ];
    for (file, text) in files {
        std::fs::write(dir.join(file), text).map_err(wrong)?;
    }
    Ok(())
}

/// `my_app` → `MyApp`，`list` → `ListApp`（`List` 是预置名字）。
fn strand_name(name: &str) -> String {
    let words = name.split('_').map(|w| w.chars().take(1).map(|c| c.to_ascii_uppercase()).chain(w.chars().skip(1)).collect::<String>());
    let name: String = words.collect();
    if x_sema::prelude::contains(&name) {
        return name + "App";
    }
    name
}
