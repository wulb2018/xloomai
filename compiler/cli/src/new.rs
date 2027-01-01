//! `x new`：建一个能检查、测试、运行的新项目（spec/run.md 第 1 节）。

use std::path::Path;
use std::process::ExitCode;

const CODE: &str = r#"/// Greetings.
strand STRAND @1 {
    keep count: I64 = 0

    /// Greet a person.
    /// name: the name of the person
    tool greet(name: String len 1..=20) -> String {
        set count = count + 1
        return "Hello, \{name}! This is greeting number \{count}."
    }
}
"#;

const TEST: &str = r#"test "counts the greetings" {
    const h = weave STRAND
    expect h.greet("Ada") == "Hello, Ada! This is greeting number 1."
    expect h.greet("Alan") == "Hello, Alan! This is greeting number 2."
}
"#;

pub fn run(path: &str) -> ExitCode {
    let dir = Path::new(path);
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match make(dir, name) {
        Ok(()) => {
            let at = crate::display(dir);
            println!("created {at}; next:\n  x test {at}\n  x run {at} greet name=Ada\n  x run {at}");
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
        return Err(format!("`{name}` cannot be a package name: start with a lowercase letter, followed by lowercase letters, digits and underscores, such as my_app"));
    }
    if x_syntax::token::Kw::from_str(name).is_some() {
        return Err(format!("`{name}` is a keyword, so it cannot be a package name; choose another one"));
    }
    let wrong = |e: std::io::Error| format!("{}: cannot write: {e}", crate::display(dir));
    std::fs::create_dir_all(dir).map_err(wrong)?;
    if std::fs::read_dir(dir).map_err(wrong)?.next().is_some() {
        return Err(format!("{} is not empty; choose another name or empty it first", crate::display(dir)));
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
