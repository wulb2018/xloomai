//! 每个编号的说明必须随命令行发布，正反例都交给实际的检查器。
use std::{collections::BTreeSet, fs, path::Path, process::Command};

use serde_json::Value;

const X: &str = env!("CARGO_BIN_EXE_x");

fn explain(args: &[&str]) -> String {
    let out = Command::new(X).arg("explain").args(args).output().unwrap();
    assert!(out.status.success(), "{args:?} {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[path = "explain/example.rs"]
mod examples;

#[test]
fn every_code_and_example() {
    // X0034 的例子刻意超过嵌套上限，沿用 x check 的线程栈。
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(check_chapters)
        .unwrap()
        .join()
        .unwrap();
}

fn check_chapters() {
    let spec: BTreeSet<_> = include_str!("../../../spec/diagnostics.md")
        .lines()
        .filter(|l| l.starts_with("| X"))
        .map(|l| l.split_whitespace().nth(1).unwrap())
        .collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/errors");
    let mut seen = BTreeSet::new();
    let tmp = std::env::temp_dir().join(format!(
        "x_explain_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&tmp).unwrap();
    for file in fs::read_dir(root).unwrap() {
        let file = file.unwrap().path();
        if !file.extension().is_some_and(|x| x == "md") {
            continue;
        }
        let text = fs::read_to_string(file).unwrap();
        for section in text.split("## ").skip(1) {
            let (code, title) = section.lines().next().unwrap().split_once("  ").unwrap();
            assert!(seen.insert(code.to_string()) && spec.contains(code) && !title.is_empty(), "{code}");
            let e: Value = serde_json::from_str(&explain(&[code, "--json"])).unwrap();
            assert_eq!(e["code"], code);
            assert_eq!(e["title"], title);
            assert!(!e["text"].as_str().unwrap().is_empty());
            assert!(explain(&[code]).starts_with(&format!("{code}  {title}\n")));
            let weave = matches!(code, "X0820" | "X0821");
            let mut counts = [0, 0];
            let mut lines = section.lines();
            while let Some(line) = lines.next() {
                if !line.starts_with("```") {
                    continue;
                }
                let wrong = line != "```x";
                if wrong {
                    let kind = if weave { "weave" } else { "error" };
                    assert_eq!(line, format!("```x {kind} {code}"));
                }
                let mut body = vec![];
                loop {
                    let s = lines.next().expect("代码块没有结束");
                    if s == "```" {
                        break;
                    }
                    body.push(s);
                }
                let body = body.join("\n");
                let key = if wrong { "wrong" } else { "right" };
                let n = &mut counts[usize::from(wrong)];
                assert_eq!(e[key][*n], body, "{code}");
                examples::example(&tmp.join(format!("{code}-{key}-{n}")), code, &body, wrong && !weave);
                *n += 1;
            }
            assert_eq!(counts[0] > 0, code < "X1001", "{code}");
            assert_eq!(counts[1] > 0, code < "X1001" && code != "X0472", "{code}");
        }
    }
    assert_eq!(seen.iter().map(String::as_str).collect::<BTreeSet<_>>(), spec);
    assert_eq!(
        explain(&[])
            .lines()
            .map(|l| l.split_whitespace().next().unwrap())
            .collect::<Vec<_>>(),
        spec.into_iter().collect::<Vec<_>>()
    );
    fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn aliases_errors_and_hint() {
    let normal = explain(&["X0320"]);
    assert!(normal.contains("Wrong:") && normal.contains("Right:"));
    assert_eq!(normal, explain(&["320"]));
    assert_eq!(normal, explain(&["x0320"]));
    for (code, near) in [("X9999", false), ("X0320x", false), ("X0370", true)] {
        let out = Command::new(X).args(["explain", code]).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        let msg = String::from_utf8(out.stderr).unwrap();
        assert!(msg.contains(&format!("there is no diagnostic {code}")));
        assert_eq!(msg.contains("did you mean"), near);
    }
    let dir = std::env::temp_dir().join(format!("x_check_hint_{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("example.x");
    fs::write(&path, "const a: Bool = 2\nconst b: U8 = 600\n").unwrap();
    for json in [false, true] {
        let mut cmd = Command::new(X);
        cmd.arg("check").arg(&path).env("NO_COLOR", "1");
        if json {
            cmd.arg("--json");
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        let summary = String::from_utf8(out.stderr).unwrap();
        let body = String::from_utf8(out.stdout).unwrap();
        assert!(body.contains("X0320") && body.contains("X0321"), "{body}");
        assert!(!body.contains("run x explain"));
        if json {
            assert!(summary.is_empty());
        } else {
            assert!(summary.ends_with("run x explain X0320 to learn more\n"));
            assert_eq!(summary.matches("run x explain").count(), 1);
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
