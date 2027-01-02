//! 从随编译器发布的英文手册读取诊断说明。围栏和编号由集成测试核对。
use std::process::ExitCode;

const CHAPTERS: &[&str] = &[
    include_str!("../../../docs/errors/syntax.md"),
    include_str!("../../../docs/errors/packages.md"),
    include_str!("../../../docs/errors/names.md"),
    include_str!("../../../docs/errors/types.md"),
    include_str!("../../../docs/errors/strands.md"),
    include_str!("../../../docs/errors/testing.md"),
    include_str!("../../../docs/errors/network.md"),
    include_str!("../../../docs/errors/membranes.md"),
    include_str!("../../../docs/errors/effects.md"),
    include_str!("../../../docs/errors/weaving.md"),
    include_str!("../../../docs/errors/xir.md"),
];

#[derive(serde::Serialize)]
struct Entry<'a> {
    code: &'a str,
    title: &'a str,
    text: String,
    wrong: Vec<String>,
    right: Vec<String>,
}

fn entries() -> impl Iterator<Item = Entry<'static>> {
    CHAPTERS.iter().flat_map(|doc| doc.split("## ").skip(1)).map(|section| {
        let mut lines = section.lines();
        let (code, title) = lines.next().unwrap().split_once("  ").unwrap();
        let mut entry = Entry {
            code,
            title,
            text: String::new(),
            wrong: vec![],
            right: vec![],
        };
        let mut text = Vec::new();
        while let Some(line) = lines.next() {
            if line.starts_with("```x") {
                let body = lines.by_ref().take_while(|l| *l != "```").collect::<Vec<_>>().join("\n");
                if line == "```x" {
                    entry.right.push(body);
                } else {
                    entry.wrong.push(body);
                }
            } else {
                text.push(line);
            }
        }
        entry.text = text.join("\n").trim().to_owned();
        entry
    })
}

fn show(label: &str, examples: &[String]) {
    for example in examples {
        println!("\n{label}:\n");
        for line in example.lines() {
            println!("    {line}");
        }
    }
}

pub fn run(arg: Option<&str>, json: bool) -> ExitCode {
    let Some(arg) = arg else {
        if json {
            let list: Vec<_> = entries().map(|e| serde_json::json!({"code": e.code, "title": e.title})).collect();
            println!("{}", serde_json::to_string(&list).unwrap());
        } else {
            for e in entries() {
                println!("{}  {}", e.code, e.title);
            }
        }
        return ExitCode::SUCCESS;
    };
    let digits = arg.strip_prefix(['X', 'x']).unwrap_or(arg);
    let code = if (1..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit()) {
        format!("X{digits:0>4}")
    } else {
        arg.to_owned()
    };
    if let Some(e) = entries().find(|e| e.code == code) {
        if json {
            println!("{}", serde_json::to_string(&e).unwrap());
        } else {
            println!("{}  {}\n\n{}", e.code, e.title, e.text);
            show("Wrong", &e.wrong);
            show("Right", &e.right);
        }
        return ExitCode::SUCCESS;
    }
    eprintln!("there is no diagnostic {code}");
    if code.len() == 5 && code.starts_with('X') && code[1..].bytes().all(|b| b.is_ascii_digit()) {
        let near: Vec<_> = entries()
            .filter(|e| e.code.bytes().zip(code.bytes()).filter(|(a, b)| a != b).count() == 1)
            .map(|e| e.code)
            .collect();
        if !near.is_empty() {
            eprintln!("did you mean {}?", near.join(" or "));
        }
    }
    ExitCode::from(1)
}
